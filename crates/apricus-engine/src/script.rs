use crate::{
    fetch_text_from, fetch_text_request, resolve_url, NavigationRequest, ResourceLoader,
    ResourceRequest,
};
use apricus_css::parser::parse_inline_style;
use apricus_css::selector::SelectorList;
use apricus_css::style::ComputedStyleMap;
use apricus_css::value::ViewportSize;
use apricus_core::DisplayList;
use apricus_dom::{Document, Namespace, NodeId, NodeKind};
use apricus_layout::LayoutTree;
use boa_engine::{
    context::time::JsInstant,
    job::{GenericJob, Job, JobExecutor, NativeAsyncJob, PromiseJob},
    js_string, native_function::NativeFunctionPointer, object::builtins::JsArray,
    object::FunctionObjectBuilder, object::ObjectInitializer, property::Attribute as JsAttribute,
    property::PropertyDescriptor, Context, JsObject, JsResult, JsString, JsValue, NativeFunction,
    Source,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread;

const LOOP_LIMIT: u64 = 10_000_000;
const RECURSION_LIMIT: usize = 256;
const MAX_SCRIPT_BYTES: usize = 8 * 1024 * 1024;
const MAX_TIMER_RUNS: usize = 1024;
const MAX_JOBS_PER_DRAIN: usize = 1024;
const WINDOW_LISTENER_KEY: u32 = u32::MAX;

#[derive(Default)]
struct BoundedJobExecutor {
    async_jobs: RefCell<VecDeque<NativeAsyncJob>>,
    finalization_jobs: RefCell<VecDeque<NativeAsyncJob>>,
    promise_jobs: RefCell<VecDeque<PromiseJob>>,
    generic_jobs: RefCell<VecDeque<GenericJob>>,
    clock_jobs: RefCell<BTreeMap<JsInstant, VecDeque<Job>>>,
}

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

impl JobExecutor for BoundedJobExecutor {
    fn enqueue_job(self: Rc<Self>, job: Job, context: &mut Context) {
        match job {
            Job::AsyncJob(job) => self.async_jobs.borrow_mut().push_back(job),
            Job::FinalizationRegistryCleanupJob(job) => {
                self.finalization_jobs.borrow_mut().push_back(job)
            }
            Job::PromiseJob(job) => self.promise_jobs.borrow_mut().push_back(job),
            Job::GenericJob(job) => self.generic_jobs.borrow_mut().push_back(job),
            Job::TimeoutJob(job) => {
                let due = context.clock().now() + job.timeout();
                self.clock_jobs
                    .borrow_mut()
                    .entry(due)
                    .or_default()
                    .push_back(Job::TimeoutJob(job));
            }
            Job::IntervalJob(job) => {
                let due = context.clock().now() + job.interval();
                self.clock_jobs
                    .borrow_mut()
                    .entry(due)
                    .or_default()
                    .push_back(Job::IntervalJob(job));
            }
            _ => unreachable!("unsupported Boa job type"),
        }
    }

    fn run_jobs(self: Rc<Self>, context: &mut Context) -> JsResult<()> {
        for _ in 0..MAX_JOBS_PER_DRAIN {
            let job = self
                .async_jobs
                .borrow_mut()
                .pop_front()
                .map(Job::AsyncJob)
                .or_else(|| {
                    self.finalization_jobs
                        .borrow_mut()
                        .pop_front()
                        .map(Job::FinalizationRegistryCleanupJob)
                })
                .or_else(|| self.take_due_clock_job(context.clock().now()))
                .or_else(|| {
                    self.promise_jobs
                        .borrow_mut()
                        .pop_front()
                        .map(Job::PromiseJob)
                })
                .or_else(|| {
                    self.generic_jobs
                        .borrow_mut()
                        .pop_front()
                        .map(Job::GenericJob)
                });
            let Some(job) = job else {
                break;
            };
            self.run_job(job, context)?;
            context.clear_kept_objects();
        }
        Ok(())
    }
}

impl BoundedJobExecutor {
    fn take_due_clock_job(&self, now: JsInstant) -> Option<Job> {
        let mut jobs = self.clock_jobs.borrow_mut();
        let (&due, _) = jobs.first_key_value()?;
        if due > now {
            return None;
        }
        let mut due_jobs = jobs.remove(&due)?;
        let job = due_jobs.pop_front()?;
        if !due_jobs.is_empty() {
            jobs.insert(due, due_jobs);
        }
        Some(job)
    }

    fn reschedule_interval(&self, job: boa_engine::job::IntervalJob, due: JsInstant) {
        self.clock_jobs
            .borrow_mut()
            .entry(due)
            .or_default()
            .push_back(Job::IntervalJob(job));
    }

    fn run_job(&self, job: Job, context: &mut Context) -> JsResult<()> {
        match job {
            Job::AsyncJob(job) | Job::FinalizationRegistryCleanupJob(job) => {
                let context = RefCell::new(context);
                block_on(job.call(&context)).map(|_| ())
            }
            Job::PromiseJob(job) => job.call(context).map(|_| ()),
            Job::GenericJob(job) => job.call(context).map(|_| ()),
            Job::TimeoutJob(job) => {
                if !job.cancelled() {
                    job.call(context)?;
                }
                Ok(())
            }
            Job::IntervalJob(job) => {
                if !job.cancelled() {
                    let due = context.clock().now() + job.interval();
                    job.call(context)?;
                    if !job.cancelled() {
                        self.reschedule_interval(job, due);
                    }
                }
                Ok(())
            }
            _ => unreachable!("unsupported Boa job type"),
        }
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut task_context = TaskContext::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut task_context) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}

#[derive(Default)]
pub struct ScriptOutcome {
    pub console: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Default, Clone)]
pub struct StorageState {
    areas: Rc<RefCell<HashMap<String, (StorageArea, StorageArea)>>>,
}

type StorageArea = Rc<RefCell<HashMap<String, String>>>;

impl StorageState {
    fn for_url(&self, url: Option<&str>) -> (StorageArea, StorageArea) {
        let origin = url
            .and_then(|value| url::Url::parse(value).ok())
            .map(|url| match url.scheme() {
                "http" | "https" => url.origin().ascii_serialization(),
                "file" => "file://".to_owned(),
                _ => url.origin().ascii_serialization(),
            })
            .filter(|origin| !origin.is_empty())
            .or_else(|| {
                url.filter(|value| !value.trim().is_empty())
                    .map(|value| format!("path:{}", Path::new(value).parent().unwrap_or(Path::new(value)).display()))
            })
            .unwrap_or_else(|| "about:blank".to_owned());
        let mut areas = self.areas.borrow_mut();
        areas
            .entry(origin)
            .or_insert_with(|| {
                (
                    Rc::new(RefCell::new(HashMap::new())),
                    Rc::new(RefCell::new(HashMap::new())),
                )
            })
            .clone()
    }
}

struct LayoutSnapshot {
    styles: ComputedStyleMap,
    tree: LayoutTree,
}

#[derive(Clone)]
struct Host {
    document: Rc<RefCell<Document>>,
    base_url: Option<String>,
    loader: Arc<dyn ResourceLoader>,
    viewport: Rc<Cell<ViewportSize>>,
    layout: Rc<RefCell<Option<Rc<LayoutSnapshot>>>>,
    paint_revision: Rc<Cell<u64>>,
    elements: Rc<RefCell<HashMap<u32, JsObject>>>,
    listeners: Rc<RefCell<HashMap<(u32, String), Vec<JsObject>>>>,
    timers: Rc<RefCell<Vec<JsObject>>>,
    onload: Rc<RefCell<Vec<JsObject>>>,
    console: Rc<RefCell<Vec<String>>>,
    cookie: Rc<RefCell<String>>,
    local_storage: Rc<RefCell<HashMap<String, String>>>,
    session_storage: Rc<RefCell<HashMap<String, String>>>,
    control_values: Rc<RefCell<HashMap<u32, String>>>,
    navigation: Rc<RefCell<Option<NavigationRequest>>>,
}

impl Host {
    fn from_context(context: &Context) -> Option<Host> {
        context.get_data::<Host>().cloned()
    }

    fn invalidate(&self) {
        self.layout.borrow_mut().take();
        self.paint_revision
            .set(self.paint_revision.get().wrapping_add(1));
    }
}

fn layout_snapshot(host: &Host) -> Rc<LayoutSnapshot> {
    if let Some(snapshot) = host.layout.borrow().as_ref() {
        return Rc::clone(snapshot);
    }
    let snapshot = Rc::new(compute_layout_snapshot(host));
    *host.layout.borrow_mut() = Some(Rc::clone(&snapshot));
    snapshot
}

fn compute_layout_snapshot(host: &Host) -> LayoutSnapshot {
    let document = host.document.borrow();
    let viewport = host.viewport.get();
    let mut resolver = apricus_css::style::StyleResolver::new();
    resolver.viewport = viewport;
    resolver.media.width = viewport.width;
    resolver.media.height = viewport.height;
    resolver.collect_document_styles = false;
    resolver.base_url = host.base_url.clone();
    resolver.document_sheets = crate::load_stylesheets(
        &document,
        host.base_url.as_deref(),
        host.loader.as_ref(),
        &resolver.media,
    );
    let loader = Arc::clone(&host.loader);
    let base_url = host.base_url.clone();
    resolver.stylesheet_loader = Some(Box::new(move |url: &str| {
        fetch_text_from(loader.as_ref(), url, base_url.as_deref())
    }));
    let styles = resolver.resolve(&document);
    let images = crate::load_images(
        &document,
        &styles,
        host.base_url.as_deref(),
        host.loader.as_ref(),
    );
    let fonts = apricus_layout::system_fonts();
    let tree = apricus_layout::compute_layout_with_resources(
        &document,
        &styles,
        viewport,
        fonts,
        &images,
    );
    LayoutSnapshot { styles, tree }
}

struct ScriptSource {
    code: String,
}

pub fn execute_scripts(
    document: Document,
    base_url: Option<&str>,
    loader: Arc<dyn ResourceLoader>,
    viewport: ViewportSize,
) -> (Document, ScriptOutcome) {
    if collect_scripts(&document, base_url, loader.as_ref()).is_empty() {
        return (document, ScriptOutcome::default());
    }
    let mut runtime = ScriptRuntime::new(document, base_url, loader, viewport);
    runtime.run_document_scripts();
    let outcome = runtime.outcome();
    (runtime.into_document(), outcome)
}

pub struct ScriptRuntime {
    context: Context,
    host: Host,
    document: Rc<RefCell<Document>>,
    scripts: Vec<ScriptSource>,
    errors: Vec<String>,
}

impl ScriptRuntime {
    pub fn new(
        document: Document,
        base_url: Option<&str>,
        loader: Arc<dyn ResourceLoader>,
        viewport: ViewportSize,
    ) -> Self {
        Self::new_with_storage(
            document,
            base_url,
            loader,
            viewport,
            &StorageState::default(),
        )
    }

    pub fn new_with_storage(
        document: Document,
        base_url: Option<&str>,
        loader: Arc<dyn ResourceLoader>,
        viewport: ViewportSize,
        storage: &StorageState,
    ) -> Self {
        let scripts = collect_scripts(&document, base_url, loader.as_ref());
        let shared_document = Rc::new(RefCell::new(document));
        let (local_storage, session_storage) = storage.for_url(base_url);
        let host = Host {
            document: Rc::clone(&shared_document),
            base_url: base_url.map(str::to_owned),
            loader,
            viewport: Rc::new(Cell::new(viewport)),
            layout: Rc::new(RefCell::new(None)),
            paint_revision: Rc::new(Cell::new(0)),
            elements: Rc::new(RefCell::new(HashMap::new())),
            listeners: Rc::new(RefCell::new(HashMap::new())),
            timers: Rc::new(RefCell::new(Vec::new())),
            onload: Rc::new(RefCell::new(Vec::new())),
            console: Rc::new(RefCell::new(Vec::new())),
            cookie: Rc::new(RefCell::new(String::new())),
            local_storage,
            session_storage,
            control_values: Rc::new(RefCell::new(HashMap::new())),
            navigation: Rc::new(RefCell::new(None)),
        };

        let mut context = Context::builder()
            .job_executor(Rc::new(BoundedJobExecutor::default()))
            .build()
            .expect("script context should build");
        let mut limits = context.runtime_limits();
        limits.set_loop_iteration_limit(LOOP_LIMIT);
        limits.set_recursion_limit(RECURSION_LIMIT);
        context.set_runtime_limits(limits);

        let mut errors = Vec::new();
        if install_globals(&mut context, &host).is_err() {
            errors.push("failed to initialize DOM bindings".to_owned());
        }
        Self {
            context,
            host,
            document: shared_document,
            scripts,
            errors,
        }
    }

    pub fn run_document_scripts(&mut self) {
        let scripts = std::mem::take(&mut self.scripts);
        let ScriptRuntime {
            context,
            host,
            errors,
            ..
        } = self;
        for script in scripts {
            if let Err(error) = context.eval(Source::from_bytes(&script.code)) {
                errors.push(format_js_error(&error));
            }
        }
        run_load_events(context, errors);
        run_timers(context, host, errors);
        drain_jobs(context, errors);
    }

    pub fn pending_navigation(&self) -> Option<NavigationRequest> {
        self.host.navigation.borrow().clone()
    }

    pub fn take_navigation(&mut self) -> Option<NavigationRequest> {
        self.host.navigation.borrow_mut().take()
    }

    pub fn outcome(&self) -> ScriptOutcome {
        ScriptOutcome {
            console: self.host.console.borrow().clone(),
            errors: self.errors.clone(),
        }
    }

    pub fn console(&self) -> Vec<String> {
        self.host.console.borrow().clone()
    }

    pub fn script_errors(&self) -> &[String] {
        &self.errors
    }

    pub fn set_viewport(&mut self, viewport: ViewportSize) {
        self.host.viewport.set(viewport);
        self.host.invalidate();
    }

    pub fn paint_revision(&self) -> u64 {
        self.host.paint_revision.get()
    }

    pub fn with_document<R>(&self, f: impl FnOnce(&Document) -> R) -> R {
        f(&self.document.borrow())
    }

    pub fn title(&self) -> Option<String> {
        crate::document_title(&self.document.borrow())
    }

    pub fn paint(&self, scroll_x: f64, scroll_y: f64) -> DisplayList {
        let snapshot = layout_snapshot(&self.host);
        let fonts = apricus_layout::system_fonts();
        apricus_layout::paint_tree_with_scroll(&snapshot.tree, fonts, scroll_x, scroll_y)
    }

    pub fn hit_test(&self, x: f64, y: f64) -> Option<NodeId> {
        let snapshot = layout_snapshot(&self.host);
        let document = self.document.borrow();
        let mut best: Option<(f64, NodeId)> = None;
        for layout in snapshot.tree.iter() {
            let Some(node) = layout.node() else {
                continue;
            };
            if document.element(node).is_none() {
                continue;
            }
            let rect = layout.geometry().border_box;
            if x < rect.x || y < rect.y || x > rect.right() || y > rect.bottom() {
                continue;
            }
            let area = rect.width * rect.height;
            if best.is_none_or(|(best_area, _)| area <= best_area) {
                best = Some((area, node));
            }
        }
        best.map(|(_, node)| node)
    }

    pub fn dispatch_event_at(&mut self, event_type: &str, x: f64, y: f64) -> bool {
        let Some(target) = self.hit_test(x, y) else {
            return false;
        };
        let result = dispatch_event_for(target.raw(), event_type, &mut self.context);
        match result {
            Ok(prevented) => {
                if event_type.eq_ignore_ascii_case("click") && !prevented {
                    run_default_action(target.raw(), &self.host, &mut self.context);
                }
            }
            Err(error) => self.errors.push(format_js_error(&error)),
        }
        self.tick();
        true
    }

    pub fn key_press(&mut self, key: &str) -> bool {
        let target = {
            let document = self.document.borrow();
            let root = document.root();
            document
                .descendants(root)
                .find(|node| {
                    document.element(*node).is_some_and(|element| {
                        document.resolve(element.name).eq_ignore_ascii_case("body")
                    })
                })
                .unwrap_or(root)
        };
        for event_type in ["keydown", "keyup"] {
            if let Err(error) =
                dispatch_event_with_key(target.raw(), event_type, Some(key), &mut self.context)
            {
                self.errors.push(format_js_error(&error));
            }
        }
        self.tick();
        true
    }

    pub fn eval_script(&mut self, code: &str) -> String {
        let ScriptRuntime {
            context,
            errors,
            ..
        } = self;
        let result = match context.eval(Source::from_bytes(code)) {
            Ok(value) => value
                .to_string(context)
                .map(|text| text.to_std_string_escaped())
                .unwrap_or_else(|_| "undefined".to_owned()),
            Err(error) => {
                let message = format_js_error(&error);
                errors.push(message.clone());
                format!("Uncaught {message}")
            }
        };
        drain_jobs(context, errors);
        result
    }

    pub fn tick(&mut self) {
        let ScriptRuntime {
            context,
            host,
            errors,
            ..
        } = self;
        run_timers(context, host, errors);
        drain_jobs(context, errors);
    }

    pub fn into_document(self) -> Document {
        let ScriptRuntime {
            context,
            host,
            document,
            ..
        } = self;
        drop(context);
        drop(host);
        Rc::try_unwrap(document)
            .map(RefCell::into_inner)
            .unwrap_or_else(|_| Document::new())
    }
}

fn format_js_error(error: &boa_engine::JsError) -> String {
    error.to_string()
}

fn collect_scripts(
    document: &Document,
    base_url: Option<&str>,
    loader: &dyn ResourceLoader,
) -> Vec<ScriptSource> {
    let mut scripts = Vec::new();
    for node in document.descendants_inclusive(document.root()) {
        let Some(element) = document.element(node) else {
            continue;
        };
        if element.namespace != Namespace::Html {
            continue;
        }
        if !document.resolve(element.name).eq_ignore_ascii_case("script") {
            continue;
        }
        if let Some(kind) = document.attribute(node, "type") {
            let lower = kind.trim().to_ascii_lowercase();
            if !lower.is_empty()
                && !matches!(
                    lower.as_str(),
                    "text/javascript"
                        | "application/javascript"
                        | "application/x-javascript"
                        | "text/ecmascript"
                        | "application/ecmascript"
                        | "text/jscript"
                        | "text/livescript"
                )
            {
                continue;
            }
        }
        if let Some(src) = document.attribute(node, "src") {
            if src.trim().is_empty() {
                continue;
            }
            let url = resolve_url(base_url, src);
            if let Some(code) = fetch_text_from(loader, &url, base_url) {
                if code.len() <= MAX_SCRIPT_BYTES {
                    scripts.push(ScriptSource { code });
                }
            }
            continue;
        }
        let mut code = String::new();
        for child in document.descendants(node) {
            if let Some(NodeKind::Text(text)) = document.kind(child) {
                code.push_str(text);
            }
        }
        if !code.trim().is_empty() && code.len() <= MAX_SCRIPT_BYTES {
            scripts.push(ScriptSource { code });
        }
    }
    scripts
}

fn install_globals(context: &mut Context, host: &Host) -> JsResult<()> {
    context.insert_data(host.clone());
    let window = context.global_object();
    window.set(js_string!("window"), window.clone(), false, context)?;
    window.set(js_string!("self"), window.clone(), false, context)?;
    window.set(js_string!("top"), window.clone(), false, context)?;
    window.set(js_string!("parent"), window.clone(), false, context)?;

    let document_object = build_document_object(context)?;
    window.set(js_string!("document"), document_object, false, context)?;

    let local_storage = build_storage_object(context, "local")?;
    let session_storage = build_storage_object(context, "session")?;
    window.set(js_string!("localStorage"), local_storage, false, context)?;
    window.set(js_string!("sessionStorage"), session_storage, false, context)?;
    define_accessor(&window, "innerWidth", window_inner_width_get, None, context)?;
    define_accessor(&window, "innerHeight", window_inner_height_get, None, context)?;
    define_accessor(&window, "devicePixelRatio", window_dpr_get, None, context)?;

    let console = ObjectInitializer::new(context)
        .function(NativeFunction::from_fn_ptr(console_log), js_string!("log"), 1)
        .function(NativeFunction::from_fn_ptr(console_log), js_string!("info"), 1)
        .function(NativeFunction::from_fn_ptr(console_log), js_string!("warn"), 1)
        .function(NativeFunction::from_fn_ptr(console_log), js_string!("error"), 1)
        .function(NativeFunction::from_fn_ptr(console_log), js_string!("debug"), 1)
        .build();
    window.set(js_string!("console"), console, false, context)?;

    context.register_global_callable(
        js_string!("setTimeout"),
        2,
        NativeFunction::from_fn_ptr(set_timeout),
    )?;
    context.register_global_callable(
        js_string!("setInterval"),
        2,
        NativeFunction::from_fn_ptr(set_timeout),
    )?;
    context.register_global_callable(
        js_string!("requestAnimationFrame"),
        1,
        NativeFunction::from_fn_ptr(set_timeout),
    )?;
    context.register_global_callable(
        js_string!("clearTimeout"),
        1,
        NativeFunction::from_fn_ptr(noop_function),
    )?;
    context.register_global_callable(
        js_string!("clearInterval"),
        1,
        NativeFunction::from_fn_ptr(noop_function),
    )?;
    context.register_global_callable(
        js_string!("alert"),
        1,
        NativeFunction::from_fn_ptr(noop_function),
    )?;
    context.register_global_callable(
        js_string!("addEventListener"),
        2,
        NativeFunction::from_fn_ptr(window_add_event_listener),
    )?;
    context.register_global_callable(
        js_string!("removeEventListener"),
        2,
        NativeFunction::from_fn_ptr(noop_function),
    )?;
    context.register_global_callable(
        js_string!("encodeURIComponent"),
        1,
        NativeFunction::from_fn_ptr(encode_uri_component),
    )?;
    context.register_global_callable(
        js_string!("decodeURIComponent"),
        1,
        NativeFunction::from_fn_ptr(decode_uri_component),
    )?;
    context.register_global_callable(
        js_string!("getComputedStyle"),
        1,
        NativeFunction::from_fn_ptr(get_computed_style),
    )?;
    context.register_global_callable(
        js_string!("__apricusFetch"),
        1,
        NativeFunction::from_fn_ptr(internal_fetch),
    )?;
    context.register_global_callable(
        js_string!("__apricusResolve"),
        1,
        NativeFunction::from_fn_ptr(internal_resolve),
    )?;
    context.register_global_callable(
        js_string!("__apricusNavigate"),
        1,
        NativeFunction::from_fn_ptr(internal_navigate),
    )?;
    if let Err(error) = context.eval(Source::from_bytes(BROWSER_PRELUDE)) {
        return Err(error);
    }

    let location = ObjectInitializer::new(context)
        .property(
            js_string!("href"),
            JsString::from(host.base_url.clone().unwrap_or_default()),
            JsAttribute::all(),
        )
        .property(
            js_string!("protocol"),
            JsString::from(protocol_of(host.base_url.as_deref())),
            JsAttribute::all(),
        )
        .build();
    window.set(js_string!("location"), location, false, context)?;
    define_accessor(
        &window,
        "onload",
        window_onload_get,
        Some(window_onload_set),
        context,
    )?;
    Ok(())
}

fn protocol_of(base: Option<&str>) -> String {
    let Some(base) = base else {
        return "file:".to_owned();
    };
    match base.find("://") {
        Some(index) => format!("{}:", &base[..index]),
        None => "file:".to_owned(),
    }
}

fn build_document_object(context: &mut Context) -> JsResult<JsObject> {
    let object = ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(document_get_element_by_id),
            js_string!("getElementById"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_get_elements_by_tag_name),
            js_string!("getElementsByTagName"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_get_elements_by_class_name),
            js_string!("getElementsByClassName"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_query_selector),
            js_string!("querySelector"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_query_selector_all),
            js_string!("querySelectorAll"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_create_element),
            js_string!("createElement"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_create_text_node),
            js_string!("createTextNode"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(document_create_comment),
            js_string!("createComment"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_add_event_listener),
            js_string!("addEventListener"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(noop_function),
            js_string!("removeEventListener"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(dispatch_event),
            js_string!("dispatchEvent"),
            1,
        )
        .build();
    let root = Host::from_context(context).and_then(|host| {
        let document = host.document.borrow();
        let root = document.root();
        Some(root.raw())
    });
    if let Some(raw) = root {
        set_node_marker(&object, raw, context)?;
    }
    define_accessor(
        &object,
        "documentElement",
        document_element_get,
        None,
        context,
    )?;
    define_accessor(&object, "head", document_head_get, None, context)?;
    define_accessor(&object, "body", document_body_get, Some(document_body_set), context)?;
    define_accessor(&object, "title", document_title_get, Some(document_title_set), context)?;
    define_accessor(&object, "cookie", document_cookie_get, Some(document_cookie_set), context)?;
    define_accessor(&object, "readyState", document_ready_state_get, None, context)?;
    define_accessor(
        &object,
        "defaultView",
        document_default_view_get,
        None,
        context,
    )?;
    define_accessor(&object, "URL", document_url_get, None, context)?;
    define_accessor(&object, "location", document_location_get, None, context)?;
    Ok(object)
}

const BROWSER_PRELUDE: &str = r#"
(function () {
  function supportedMethod(method) {
    return ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'].indexOf(method) !== -1;
  }
  function headersFor(input) {
    var headers = [];
    if (input && typeof input === 'object') {
      Object.keys(input).forEach(function (name) { headers.push([name, String(input[name])]); });
    }
    return headers;
  }
  function responseFor(response) {
    return {
      ok: response.ok,
      status: response.status,
      statusText: response.statusText,
      url: response.url,
      headers: { get: function (name) { return response.headers[String(name).toLowerCase()] || null; } },
      text: function () { return Promise.resolve(response.text); },
      json: function () {
        return new Promise(function (resolve, reject) {
          try { resolve(JSON.parse(response.text)); } catch (error) { reject(error); }
        });
      }
    };
  }
  window.fetch = function (input, init) {
    var raw = (input && typeof input === 'object' && input.url) ? input.url : input;
    var url = __apricusResolve(String(raw));
    var options = init || {};
    var method = String(options.method || 'GET').toUpperCase();
    if (!supportedMethod(method)) {
      return Promise.reject(new TypeError('Unsupported request method'));
    }
    var body = options.body === undefined || options.body === null ? null : String(options.body);
    return new Promise(function (resolve, reject) {
      var response = __apricusFetch(url, method, body, headersFor(options.headers));
      if (response === null) { reject(new Error('Failed to fetch')); return; }
      resolve(responseFor(response));
    });
  };
  window.XMLHttpRequest = function () {
    var xhr = this;
    this.readyState = 0;
    this.status = 0;
    this.statusText = '';
    this.responseText = '';
    this.response = '';
    this._url = '';
    this._method = 'GET';
    this._headers = {};
    this.open = function (method, url) {
      xhr._method = String(method).toUpperCase();
      if (!supportedMethod(xhr._method)) { throw new TypeError('Unsupported request method'); }
      xhr._url = __apricusResolve(String(url));
      xhr.readyState = 1;
    };
    this.setRequestHeader = function (name, value) { xhr._headers[String(name)] = String(value); };
    this.getResponseHeader = function () { return null; };
    this.abort = function () {};
    this.send = function (body) {
      var response = __apricusFetch(xhr._url, xhr._method,
        body === undefined || body === null ? null : String(body), headersFor(xhr._headers));
      var ok = response !== null;
      xhr.status = ok ? response.status : 0;
      xhr.statusText = ok ? response.statusText : '';
      xhr.responseText = ok ? response.text : '';
      xhr.response = xhr.responseText;
      xhr.readyState = 4;
      if (typeof xhr.onreadystatechange === 'function') { xhr.onreadystatechange(); }
      if (ok) {
        if (typeof xhr.onload === 'function') { xhr.onload(); }
      } else if (typeof xhr.onerror === 'function') { xhr.onerror(); }
    };
  };
  window.navigator = {
    userAgent: 'Mozilla/5.0 (compatible; ApricusEngine/1.1)',
    language: 'en-US',
    languages: ['en-US'],
    platform: 'Apricus',
    onLine: true
  };
  window.Node = { ELEMENT_NODE: 1, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9 };
})();
"#;

fn internal_fetch(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let Some(url) = arg_string(args, 0, context) else {
        return Ok(JsValue::null());
    };
    let method = arg_string(args, 1, context)
        .unwrap_or_else(|| "GET".to_owned())
        .to_ascii_uppercase();
    if !matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        return Ok(JsValue::null());
    }
    let body = args
        .get(2)
        .filter(|value| !value.is_null_or_undefined())
        .and_then(|value| value.to_string(context).ok())
        .map(|value| value.to_std_string_escaped());
    let mut headers = HashMap::new();
    if let Some(array) = args.get(3).and_then(JsValue::as_object) {
        if let Ok(length) = array.get(js_string!("length"), context) {
            let length = length.to_length(context).unwrap_or(0);
            for index in 0..length.min(256) {
                let Some(pair) = array
                    .get(index, context)
                    .ok()
                    .and_then(|value| value.as_object())
                else {
                    continue;
                };
                let name = pair
                    .get(0, context)
                    .ok()
                    .and_then(|value| value.to_string(context).ok())
                    .map(|value| value.to_std_string_escaped());
                let value = pair
                    .get(1, context)
                    .ok()
                    .and_then(|value| value.to_string(context).ok())
                    .map(|value| value.to_std_string_escaped());
                if let (Some(name), Some(value)) = (name, value) {
                    headers.insert(name.to_ascii_lowercase(), value);
                }
            }
        }
    }
    let request = ResourceRequest {
        method,
        url,
        body,
        headers: headers.clone(),
        source_url: host.base_url.clone(),
    };
    let Some(response) = fetch_text_request(host.loader.as_ref(), &request) else {
        return Ok(JsValue::null());
    };
    let text = String::from_utf8_lossy(&response.body);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    let mut response_headers = ObjectInitializer::new(context);
    for (name, value) in response.headers {
        response_headers.property(
            js_string!(name.as_str()),
            JsString::from(value),
            JsAttribute::all(),
        );
    }
    let response_headers = response_headers.build();
    let response_object = ObjectInitializer::new(context)
        .property(
            js_string!("status"),
            JsValue::from(response.status),
            JsAttribute::all(),
        )
        .property(
            js_string!("statusText"),
            JsString::from(response.status_text),
            JsAttribute::all(),
        )
        .property(
            js_string!("url"),
            JsString::from(response.final_url),
            JsAttribute::all(),
        )
        .property(
            js_string!("ok"),
            JsValue::from((200..300).contains(&response.status)),
            JsAttribute::all(),
        )
        .property(
            js_string!("text"),
            JsString::from(text),
            JsAttribute::all(),
        )
        .property(
            js_string!("headers"),
            response_headers,
            JsAttribute::all(),
        )
        .build();
    Ok(response_object.into())
}

fn internal_resolve(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(url) = arg_string(args, 0, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let base = Host::from_context(context).and_then(|host| host.base_url.clone());
    let resolved = resolve_url(base.as_deref(), &url);
    Ok(JsValue::from(JsString::from(resolved)))
}

fn internal_navigate(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let Some(url) = arg_string(args, 0, context) else {
        return Ok(JsValue::undefined());
    };
    let resolved = resolve_url(host.base_url.as_deref(), &url);
    *host.navigation.borrow_mut() = Some(NavigationRequest {
        url: resolved,
        body: None,
    });
    Ok(JsValue::undefined())
}

fn document_url_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let url = Host::from_context(context)
        .and_then(|host| host.base_url.clone())
        .unwrap_or_else(|| "about:blank".to_owned());
    Ok(JsValue::from(JsString::from(url)))
}

fn document_location_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(context.global_object().get(js_string!("location"), context)?)
}

fn set_node_marker(object: &JsObject, raw: u32, context: &mut Context) -> JsResult<()> {
    object.define_property_or_throw(
        js_string!("__apricus_node"),
        PropertyDescriptor::builder()
            .value(JsValue::from(raw))
            .writable(false)
            .enumerable(false)
            .configurable(false)
            .build(),
        context,
    )?;
    Ok(())
}

fn node_raw_from_object(object: &JsObject, context: &mut Context) -> Option<u32> {
    let value = object.get(js_string!("__apricus_node"), context).ok()?;
    value.as_number().map(|raw| raw as u32)
}

fn node_raw_from_this(this: &JsValue, context: &mut Context) -> Option<u32> {
    this.as_object()
        .and_then(|object| node_raw_from_object(&object, context))
}

fn define_accessor(
    object: &JsObject,
    name: &str,
    getter: NativeFunctionPointer,
    setter: Option<NativeFunctionPointer>,
    context: &mut Context,
) -> JsResult<()> {
    let get = FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(getter))
        .name(JsString::from(name))
        .length(0)
        .build();
    let mut builder = PropertyDescriptor::builder()
        .get(get)
        .enumerable(true)
        .configurable(true);
    if let Some(setter) = setter {
        let set = FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(setter))
            .name(JsString::from(name))
            .length(1)
            .build();
        builder = builder.set(set);
    }
    object.define_property_or_throw(JsString::from(name), builder.build(), context)?;
    Ok(())
}

fn wrap_node(node: NodeId, context: &mut Context) -> JsValue {
    let Some(host) = Host::from_context(context) else {
        return JsValue::undefined();
    };
    if let Some(existing) = host.elements.borrow().get(&node.raw()) {
        return existing.clone().into();
    }
    let Ok(object) = build_node_object(node, context) else {
        return JsValue::undefined();
    };
    host.elements.borrow_mut().insert(node.raw(), object.clone());
    object.into()
}

fn build_node_object(node: NodeId, context: &mut Context) -> JsResult<JsObject> {
    let object = ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(node_append_child),
            js_string!("appendChild"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(node_remove_child),
            js_string!("removeChild"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(node_insert_before),
            js_string!("insertBefore"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(node_replace_child),
            js_string!("replaceChild"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(node_remove),
            js_string!("remove"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(node_clone_node),
            js_string!("cloneNode"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_get_attribute),
            js_string!("getAttribute"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_set_attribute),
            js_string!("setAttribute"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(element_remove_attribute),
            js_string!("removeAttribute"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_has_attribute),
            js_string!("hasAttribute"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_add_event_listener),
            js_string!("addEventListener"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(noop_function),
            js_string!("removeEventListener"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(dispatch_event),
            js_string!("dispatchEvent"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_click),
            js_string!("click"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(element_focus),
            js_string!("focus"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(element_focus),
            js_string!("blur"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(element_query_selector),
            js_string!("querySelector"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_query_selector_all),
            js_string!("querySelectorAll"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_get_elements_by_class_name),
            js_string!("getElementsByClassName"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_matches),
            js_string!("matches"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_closest),
            js_string!("closest"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_contains),
            js_string!("contains"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(element_get_bounding_client_rect),
            js_string!("getBoundingClientRect"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(element_get_client_rects),
            js_string!("getClientRects"),
            0,
        )
        .build();
    set_node_marker(&object, node.raw(), context)?;
    define_accessor(&object, "offsetWidth", offset_width_get, None, context)?;
    define_accessor(&object, "offsetHeight", offset_height_get, None, context)?;
    define_accessor(&object, "offsetLeft", offset_left_get, None, context)?;
    define_accessor(&object, "offsetTop", offset_top_get, None, context)?;
    define_accessor(&object, "clientWidth", client_width_get, None, context)?;
    define_accessor(&object, "clientHeight", client_height_get, None, context)?;
    define_accessor(&object, "clientLeft", client_left_get, None, context)?;
    define_accessor(&object, "clientTop", client_top_get, None, context)?;
    define_accessor(&object, "scrollWidth", scroll_width_get, None, context)?;
    define_accessor(&object, "scrollHeight", scroll_height_get, None, context)?;
    define_accessor(&object, "offsetParent", offset_parent_get, None, context)?;
    define_accessor(&object, "nodeType", node_type_get, None, context)?;
    define_accessor(&object, "nodeName", node_name_get, None, context)?;
    define_accessor(&object, "tagName", tag_name_get, None, context)?;
    define_accessor(&object, "id", id_get, Some(id_set), context)?;
    define_accessor(
        &object,
        "className",
        class_name_get,
        Some(class_name_set),
        context,
    )?;
    define_accessor(
        &object,
        "classList",
        class_list_get,
        None,
        context,
    )?;
    define_accessor(
        &object,
        "textContent",
        text_content_get,
        Some(text_content_set),
        context,
    )?;
    define_accessor(
        &object,
        "innerText",
        text_content_get,
        Some(text_content_set),
        context,
    )?;
    define_accessor(
        &object,
        "innerHTML",
        inner_html_get,
        Some(inner_html_set),
        context,
    )?;
    define_accessor(&object, "outerHTML", outer_html_get, None, context)?;
    define_accessor(&object, "value", control_value_get, Some(control_value_set), context)?;
    define_accessor(&object, "checked", checked_get, Some(checked_set), context)?;
    define_accessor(&object, "disabled", disabled_get, Some(disabled_set), context)?;
    define_accessor(&object, "href", attribute_get_href, Some(href_set), context)?;
    define_accessor(&object, "src", attribute_get_src, Some(src_set), context)?;
    define_accessor(&object, "type", attribute_get_type, Some(type_set), context)?;
    define_accessor(&object, "title", attribute_get_title, Some(title_set), context)?;
    define_accessor(&object, "alt", attribute_get_alt, Some(alt_set), context)?;
    define_accessor(&object, "name", attribute_get_name, Some(name_set), context)?;
    define_accessor(
        &object,
        "placeholder",
        attribute_get_placeholder,
        Some(placeholder_set),
        context,
    )?;
    define_accessor(&object, "style", style_get, None, context)?;
    define_accessor(&object, "children", children_get, None, context)?;
    define_accessor(&object, "childNodes", child_nodes_get, None, context)?;
    define_accessor(&object, "parentNode", parent_node_get, None, context)?;
    define_accessor(&object, "parentElement", parent_node_get, None, context)?;
    define_accessor(&object, "firstChild", first_child_get, None, context)?;
    define_accessor(&object, "lastChild", last_child_get, None, context)?;
    define_accessor(&object, "nextSibling", next_sibling_get, None, context)?;
    define_accessor(
        &object,
        "previousSibling",
        previous_sibling_get,
        None,
        context,
    )?;
    define_accessor(&object, "nextElementSibling", next_sibling_get, None, context)?;
    define_accessor(
        &object,
        "previousElementSibling",
        previous_sibling_get,
        None,
        context,
    )?;
    define_accessor(&object, "ownerDocument", document_default_view_get, None, context)?;
    define_accessor(&object, "hidden", hidden_get, None, context)?;
    Ok(object)
}

fn arg_string(args: &[JsValue], index: usize, context: &mut Context) -> Option<String> {
    let value = args.get(index)?;
    if value.is_null_or_undefined() {
        return None;
    }
    value
        .to_string(context)
        .ok()
        .map(|text| text.to_std_string_escaped())
}

fn node_kind_of(raw: u32, host: &Host) -> Option<NodeKind> {
    let document = host.document.borrow();
    let node = NodeId(raw);
    if !document.contains(node) {
        return None;
    }
    document.kind(node).cloned()
}

fn attr_of(raw: u32, name: &str, host: &Host) -> Option<String> {
    let document = host.document.borrow();
    document.attribute(NodeId(raw), name).map(str::to_owned)
}

fn set_attr_of(raw: u32, name: &str, value: &str, host: &Host) {
    host.invalidate();
    let mut document = host.document.borrow_mut();
    let node = NodeId(raw);
    if document.element(node).is_some() {
        document.set_attribute(node, name, value);
    }
}

fn remove_attr_of(raw: u32, name: &str, host: &Host) {
    host.invalidate();
    let node = NodeId(raw);
    let matched: Vec<bool> = {
        let document = host.document.borrow();
        document
            .element(node)
            .map(|element| {
                element
                    .attributes
                    .iter()
                    .map(|attribute| {
                        attribute.namespace == Namespace::None
                            && document.resolve(attribute.name) == name
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut document = host.document.borrow_mut();
    if let Some(element) = document.element_mut(node) {
        let mut index = 0usize;
        element.attributes.retain(|_| {
            let keep = !matched[index];
            index += 1;
            keep
        });
    }
}

fn has_attr_of(raw: u32, name: &str, host: &Host) -> bool {
    let document = host.document.borrow();
    document.attribute(NodeId(raw), name).is_some()
}

fn text_content_of(node: NodeId, document: &Document) -> String {
    let mut output = String::new();
    match document.kind(node) {
        Some(NodeKind::Text(text)) | Some(NodeKind::Comment(text)) => output.push_str(text),
        Some(NodeKind::Element(_)) | Some(NodeKind::Document) | Some(NodeKind::DocumentFragment) => {
            for child in document.descendants(node) {
                if let Some(NodeKind::Text(text)) = document.kind(child) {
                    output.push_str(text);
                }
            }
        }
        _ => {}
    }
    output
}

fn escape_html(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            _ => output.push(character),
        }
    }
    output
}

fn is_void_element(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn serialize_children(node: NodeId, document: &Document, output: &mut String) {
    for child in document.children(node) {
        serialize_node(child, document, output);
    }
}

fn serialize_node(node: NodeId, document: &Document, output: &mut String) {
    match document.kind(node) {
        Some(NodeKind::Element(element)) => {
            let name = document.resolve(element.name);
            output.push('<');
            output.push_str(name);
            for attribute in &element.attributes {
                if attribute.namespace != Namespace::None {
                    continue;
                }
                output.push(' ');
                output.push_str(document.resolve(attribute.name));
                output.push_str("=\"");
                output.push_str(&escape_html(&attribute.value));
                output.push('"');
            }
            output.push('>');
            if !is_void_element(&name.to_ascii_lowercase()) {
                serialize_children(node, document, output);
                output.push_str("</");
                output.push_str(name);
                output.push('>');
            }
        }
        Some(NodeKind::Text(text)) => output.push_str(&escape_html(text)),
        Some(NodeKind::Comment(text)) => {
            output.push_str("<!--");
            output.push_str(text);
            output.push_str("-->");
        }
        Some(NodeKind::DocumentType(doctype)) => {
            output.push_str("<!DOCTYPE ");
            output.push_str(doctype.name.as_deref().unwrap_or("html"));
            output.push('>');
        }
        _ => serialize_children(node, document, output),
    }
}

fn inner_html_of(raw: u32, host: &Host) -> String {
    let document = host.document.borrow();
    let node = NodeId(raw);
    let mut output = String::new();
    serialize_children(node, &document, &mut output);
    output
}

fn import_node(
    source: &Document,
    source_node: NodeId,
    target: &mut Document,
    parent: NodeId,
) -> Option<NodeId> {
    let new_node = match source.kind(source_node)? {
        NodeKind::Element(element) => {
            let name = source.resolve(element.name).to_owned();
            let created = target.create_element(&name, element.namespace);
            for attribute in &element.attributes {
                let attr_name = source.resolve(attribute.name);
                if attribute.namespace == Namespace::None {
                    target.set_attribute(created, attr_name, &attribute.value);
                } else {
                    let symbol = target.intern(attr_name);
                    target.set_attribute_with_namespace(
                        created,
                        symbol,
                        attribute.namespace,
                        &attribute.value,
                    );
                }
            }
            created
        }
        NodeKind::Text(text) => target.create_text(text),
        NodeKind::Comment(text) => target.create_comment(text),
        NodeKind::DocumentType(doctype) => target.create_doctype(doctype.clone()),
        NodeKind::ProcessingInstruction { target: name, data } => {
            target.create_processing_instruction(name, data)
        }
        NodeKind::DocumentFragment => target.create_document_fragment(),
        NodeKind::Document => return None,
    };
    target.append_child(parent, new_node);
    if let NodeKind::Element(_) = source.kind(source_node)? {
        for child in source.children(source_node) {
            import_node(source, child, target, new_node);
        }
    }
    Some(new_node)
}

fn clone_subtree(source_node: NodeId, document: &mut Document, deep: bool) -> Option<NodeId> {
    let kind = document.kind(source_node)?.clone();
    let new_node = match &kind {
        NodeKind::Element(element) => {
            let name = document.resolve(element.name).to_owned();
            let created = document.create_element(&name, element.namespace);
            for attribute in &element.attributes {
                let attr_name = document.resolve(attribute.name).to_owned();
                if attribute.namespace == Namespace::None {
                    document.set_attribute(created, &attr_name, &attribute.value);
                } else {
                    let symbol = document.intern(&attr_name);
                    document.set_attribute_with_namespace(
                        created,
                        symbol,
                        attribute.namespace,
                        &attribute.value,
                    );
                }
            }
            if deep {
                let children: Vec<NodeId> = document.children(source_node).collect();
                for child in children {
                    if let Some(copied) = clone_subtree(child, document, true) {
                        document.append_child(created, copied);
                    }
                }
            }
            created
        }
        NodeKind::Text(text) => document.create_text(text),
        NodeKind::Comment(text) => document.create_comment(text),
        _ => return None,
    };
    Some(new_node)
}

fn element_children_of(raw: u32, host: &Host) -> Vec<NodeId> {
    let document = host.document.borrow();
    let node = NodeId(raw);
    if !document.contains(node) {
        return Vec::new();
    }
    document
        .children(node)
        .filter(|child| matches!(document.kind(*child), Some(NodeKind::Element(_))))
        .collect()
}

fn all_children_of(raw: u32, host: &Host) -> Vec<NodeId> {
    let document = host.document.borrow();
    let node = NodeId(raw);
    if !document.contains(node) {
        return Vec::new();
    }
    document.children(node).collect()
}

fn find_element(document: &Document, root: NodeId, id: &str) -> Option<NodeId> {
    document.descendants(root).find(|node| {
        document
            .element(*node)
            .is_some_and(|_| document.attribute(*node, "id") == Some(id))
    })
}

fn find_by_tag(document: &Document, root: NodeId, name: &str) -> Vec<NodeId> {
    let lower = name.to_ascii_lowercase();
    document
        .descendants(root)
        .filter(|node| {
            document.element(*node).is_some_and(|element| {
                let local = document.resolve(element.name);
                lower == "*" || local.eq_ignore_ascii_case(&lower)
            })
        })
        .collect()
}

fn find_by_class(document: &Document, root: NodeId, names: &str) -> Vec<NodeId> {
    let wanted: Vec<&str> = names.split_ascii_whitespace().collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    document
        .descendants(root)
        .filter(|node| {
            if document.element(*node).is_none() {
                return false;
            }
            let Some(class) = document.attribute(*node, "class") else {
                return false;
            };
            let classes: Vec<&str> = class.split_ascii_whitespace().collect();
            wanted.iter().all(|want| classes.contains(want))
        })
        .collect()
}

fn find_by_selector(document: &Document, root: NodeId, selector: &str) -> Vec<NodeId> {
    let Ok(list) = SelectorList::parse(selector) else {
        return Vec::new();
    };
    document
        .descendants(root)
        .filter(|node| {
            document.element(*node).is_some() && list.matches(document, *node)
        })
        .collect()
}

fn wrap_nodes(nodes: &[NodeId], context: &mut Context) -> JsValue {
    let values: Vec<JsValue> = nodes.iter().map(|node| wrap_node(*node, context)).collect();
    JsArray::from_iter(values, context).into()
}

fn noop_function(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::undefined())
}

fn console_log(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let host = Host::from_context(context);
    let mut parts = Vec::new();
    for argument in args {
        let text = argument
            .to_string(context)
            .map(|text| text.to_std_string_escaped())
            .unwrap_or_else(|_| "[unprintable]".to_owned());
        parts.push(text);
    }
    if let Some(host) = host {
        host.console.borrow_mut().push(parts.join(" "));
    }
    Ok(JsValue::undefined())
}

fn set_timeout(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if let Some(callback) = args.first().and_then(|value| value.as_object()) {
        if let Some(host) = Host::from_context(context) {
            host.timers.borrow_mut().push(callback);
        }
    }
    Ok(JsValue::from(0))
}

fn window_add_event_listener(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    add_listener(WINDOW_LISTENER_KEY, args, context)?;
    Ok(JsValue::undefined())
}

fn add_listener(key: u32, args: &[JsValue], context: &mut Context) -> JsResult<()> {
    let Some(event_type) = arg_string(args, 0, context) else {
        return Ok(());
    };
    let Some(callback) = args.get(1).and_then(|value| value.as_object()) else {
        return Ok(());
    };
    if let Some(host) = Host::from_context(context) {
        host.listeners
            .borrow_mut()
            .entry((key, event_type.to_ascii_lowercase()))
            .or_default()
            .push(callback);
    }
    Ok(())
}

fn element_add_event_listener(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let key = node_raw_from_this(this, context).unwrap_or(WINDOW_LISTENER_KEY);
    add_listener(key, args, context)?;
    Ok(JsValue::undefined())
}

fn event_path(key: u32, host: &Host) -> Vec<u32> {
    if key == WINDOW_LISTENER_KEY {
        return vec![WINDOW_LISTENER_KEY];
    }
    let document = host.document.borrow();
    let mut path = Vec::new();
    let mut current = Some(NodeId(key));
    while let Some(node) = current {
        if !document.contains(node) {
            break;
        }
        path.push(node.raw());
        current = document.parent(node);
    }
    path.push(WINDOW_LISTENER_KEY);
    path
}

fn dispatch_event_for(key: u32, event_type: &str, context: &mut Context) -> JsResult<bool> {
    dispatch_event_with_key(key, event_type, None, context)
}

fn dispatch_event_with_key(
    key: u32,
    event_type: &str,
    key_name: Option<&str>,
    context: &mut Context,
) -> JsResult<bool> {
    let Some(host) = Host::from_context(context) else {
        return Ok(false);
    };
    let path = event_path(key, &host);
    let event_type_lower = event_type.to_ascii_lowercase();
    let target = event_target(key, &host, context);
    let mut builder = ObjectInitializer::new(context);
    builder
        .property(
            js_string!("type"),
            JsString::from(event_type),
            JsAttribute::all(),
        )
        .property(js_string!("target"), target.clone(), JsAttribute::all())
        .property(js_string!("currentTarget"), target.clone(), JsAttribute::all())
        .property(js_string!("bubbles"), JsValue::from(true), JsAttribute::all())
        .property(js_string!("cancelable"), JsValue::from(true), JsAttribute::all())
        .function(
            NativeFunction::from_fn_ptr(event_prevent_default),
            js_string!("preventDefault"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(event_stop_propagation),
            js_string!("stopPropagation"),
            0,
        );
    if let Some(key_name) = key_name {
        builder.property(
            js_string!("key"),
            JsString::from(key_name),
            JsAttribute::all(),
        );
    }
    let event = builder.build();
    define_accessor(
        &event,
        "defaultPrevented",
        event_default_prevented_get,
        None,
        context,
    )?;
    let event_value: JsValue = event.into();
    let inline_name = format!("on{event_type_lower}");
    for node_key in path {
        if event_flag(&event_value, "__apricusStopPropagation", context) {
            break;
        }
        let current = event_target(node_key, &host, context);
        if let Some(object) = event_value.as_object() {
            let _ = object.set(js_string!("currentTarget"), current.clone(), false, context);
        }
        let listeners = host
            .listeners
            .borrow()
            .get(&(node_key, event_type_lower.clone()))
            .cloned()
            .unwrap_or_default();
        for listener in listeners {
            let _ = listener.call(&current, &[event_value.clone()], context);
        }
        let property_handler = current
            .as_object()
            .and_then(|object| object.get(js_string!(inline_name.as_str()), context).ok())
            .and_then(|value| value.as_object());
        if let Some(handler) = property_handler {
            call_event_handler(&handler, &current, &event_value, context);
        } else if node_key != WINDOW_LISTENER_KEY {
            if let Some(code) = attr_of(node_key, &inline_name, &host) {
                let source = format!("(function(event){{{code}\n}})");
                if let Ok(value) = context.eval(Source::from_bytes(&source)) {
                    if let Some(handler) = value.as_object() {
                        call_event_handler(&handler, &current, &event_value, context);
                    }
                }
            }
        }
    }
    Ok(event_flag(
        &event_value,
        "__apricusDefaultPrevented",
        context,
    ))
}

fn event_target(key: u32, host: &Host, context: &mut Context) -> JsValue {
    if key == WINDOW_LISTENER_KEY {
        return context.global_object().into();
    }
    if host.document.borrow().root().raw() == key {
        return context
            .global_object()
            .get(js_string!("document"), context)
            .unwrap_or_else(|_| JsValue::undefined());
    }
    wrap_node(NodeId(key), context)
}

fn event_flag(event: &JsValue, name: &str, context: &mut Context) -> bool {
    event
        .as_object()
        .and_then(|object| object.get(js_string!(name), context).ok())
        .is_some_and(|value| value.to_boolean())
}

fn call_event_handler(
    handler: &JsObject,
    current: &JsValue,
    event: &JsValue,
    context: &mut Context,
) {
    if handler
        .call(current, &[event.clone()], context)
        .is_ok_and(|value| value == JsValue::from(false))
    {
        if let Some(object) = event.as_object() {
            let _ = object.set(
                js_string!("__apricusDefaultPrevented"),
                JsValue::from(true),
                false,
                context,
            );
        }
    }
}

fn event_prevent_default(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if let Some(event) = this.as_object() {
        event.set(
            js_string!("__apricusDefaultPrevented"),
            JsValue::from(true),
            false,
            context,
        )?;
    }
    Ok(JsValue::undefined())
}

fn event_stop_propagation(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if let Some(event) = this.as_object() {
        event.set(
            js_string!("__apricusStopPropagation"),
            JsValue::from(true),
            false,
            context,
        )?;
    }
    Ok(JsValue::undefined())
}

fn event_default_prevented_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(event_flag(
        this,
        "__apricusDefaultPrevented",
        context,
    )))
}

fn find_ancestor(document: &Document, node: NodeId, tag: &str) -> Option<NodeId> {
    let mut current = Some(node);
    while let Some(id) = current {
        if document
            .element(id)
            .is_some_and(|element| document.resolve(element.name).eq_ignore_ascii_case(tag))
        {
            return Some(id);
        }
        current = document.parent(id);
    }
    None
}

fn select_value(document: &Document, select: NodeId) -> String {
    let mut first: Option<String> = None;
    for node in document.descendants(select) {
        let Some(element) = document.element(node) else {
            continue;
        };
        if !document.resolve(element.name).eq_ignore_ascii_case("option") {
            continue;
        }
        let value = document
            .attribute(node, "value")
            .map(str::to_owned)
            .unwrap_or_else(|| text_content_of(node, document));
        if document.attribute(node, "selected").is_some() {
            return value;
        }
        if first.is_none() {
            first = Some(value);
        }
    }
    first.unwrap_or_default()
}

fn form_encode_pair(pairs: &mut String, name: &str, value: &str) {
    if !pairs.is_empty() {
        pairs.push('&');
    }
    for byte in name.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'*' => pairs.push(byte as char),
            b' ' => pairs.push('+'),
            _ => pairs.push_str(&format!("%{:02X}", byte)),
        }
    }
    pairs.push('=');
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'*' => pairs.push(byte as char),
            b' ' => pairs.push('+'),
            _ => pairs.push_str(&format!("%{:02X}", byte)),
        }
    }
}

fn build_form_submission(
    document: &Document,
    form: NodeId,
    submitter: Option<u32>,
    base_url: Option<&str>,
    control_values: &HashMap<u32, String>,
) -> Option<NavigationRequest> {
    let method = document
        .attribute(form, "method")
        .unwrap_or("get")
        .trim()
        .to_ascii_lowercase();
    let action = document.attribute(form, "action").unwrap_or("").trim().to_owned();
    let action = if action.is_empty() {
        base_url.unwrap_or("").to_owned()
    } else {
        resolve_url(base_url, &action)
    };
    let mut pairs = String::new();
    for id in document.descendants(form) {
        let Some(element) = document.element(id) else {
            continue;
        };
        if element.namespace != Namespace::Html {
            continue;
        }
        let tag = document.resolve(element.name).to_ascii_lowercase();
        if !matches!(tag.as_str(), "input" | "select" | "textarea" | "button") {
            continue;
        }
        if document.attribute(id, "disabled").is_some() {
            continue;
        }
        let name = document.attribute(id, "name").unwrap_or("").to_owned();
        if name.is_empty() {
            continue;
        }
        let kind = document
            .attribute(id, "type")
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let value = match tag.as_str() {
                "input" => match kind.as_str() {
                    "submit" | "image" | "button" | "reset" => {
                        if submitter != Some(id.raw()) {
                            continue;
                        }
                        document.attribute(id, "value").unwrap_or("").to_owned()
                    }
                    "checkbox" | "radio" => {
                        if document.attribute(id, "checked").is_none() {
                            continue;
                        }
                        document.attribute(id, "value").unwrap_or("on").to_owned()
                    }
                    "file" => continue,
                    _ => document.attribute(id, "value").unwrap_or("").to_owned(),
                },
                "textarea" => text_content_of(id, document),
                "select" => select_value(document, id),
                "button" => {
                    if submitter != Some(id.raw()) {
                        continue;
                    }
                    document.attribute(id, "value").unwrap_or("").to_owned()
                }
                _ => continue,
            };
        let value = control_values
            .get(&id.raw())
            .cloned()
            .unwrap_or(value);
        form_encode_pair(&mut pairs, &name, &value);
    }
    if method == "post" {
        return Some(NavigationRequest {
            url: action,
            body: Some(pairs),
        });
    }
    let (url, fragment) = action
        .split_once('#')
        .map_or((action.as_str(), ""), |(url, fragment)| (url, fragment));
    let mut url = url.to_owned();
    if let Some(query) = url.find('?') {
        url.truncate(query);
    }
    if !pairs.is_empty() {
        url.push('?');
        url.push_str(&pairs);
    }
    if !fragment.is_empty() {
        url.push('#');
        url.push_str(fragment);
    }
    Some(NavigationRequest { url, body: None })
}

fn run_default_action(raw: u32, host: &Host, context: &mut Context) {
    let action = {
        let document = host.document.borrow();
        let node = NodeId(raw);
        if !document.contains(node) {
            return;
        }
        let mut current = Some(node);
        let mut result = None;
        while let Some(id) = current {
            if let Some(element) = document.element(id) {
                if element.namespace == Namespace::Html {
                    let name = document.resolve(element.name).to_ascii_lowercase();
                    match name.as_str() {
                        "a" | "area" => {
                            if let Some(href) = document.attribute(id, "href") {
                                let href = href.trim();
                                if !href.is_empty()
                                    && !href.starts_with('#')
                                    && !href.to_ascii_lowercase().starts_with("javascript:")
                                {
                                    result = Some((
                                        Some(NavigationRequest {
                                            url: resolve_url(host.base_url.as_deref(), href),
                                            body: None,
                                        }),
                                        None,
                                    ));
                                    break;
                                }
                            }
                        }
                        "input" | "button" => {
                            let kind = document
                                .attribute(id, "type")
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase();
                            let is_submit = (name == "button"
                                && (kind.is_empty() || kind == "submit"))
                                || (name == "input" && (kind == "submit" || kind == "image"));
                            if is_submit {
                                if document.attribute(id, "disabled").is_none() {
                                    if let Some(form) = find_ancestor(&document, id, "form") {
                                        result = Some((None, Some((form, id))));
                                    }
                                    break;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            current = document.parent(id);
        }
        result
    };
    if let Some((Some(request), _)) = action {
        *host.navigation.borrow_mut() = Some(request);
    } else if let Some((_, Some((form, submitter)))) = action {
        if dispatch_event_for(form.raw(), "submit", context).unwrap_or(true) {
            return;
        }
        let request = {
            let document = host.document.borrow();
            build_form_submission(
                &document,
                form,
                Some(submitter.raw()),
                host.base_url.as_deref(),
                &host.control_values.borrow(),
            )
        };
        if let Some(request) = request {
            *host.navigation.borrow_mut() = Some(request);
        }
    }
}

fn dispatch_event(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let key = node_raw_from_this(this, context).unwrap_or(WINDOW_LISTENER_KEY);
    let event_type = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| object.get(js_string!("type"), context).ok())
        .and_then(|value| value.as_string())
        .map(|text| text.to_std_string_escaped())
        .or_else(|| arg_string(args, 0, context))
        .unwrap_or_else(|| "event".to_owned());
    Ok(JsValue::from(!dispatch_event_for(key, &event_type, context)?))
}

fn element_click(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let key = node_raw_from_this(this, context).unwrap_or(WINDOW_LISTENER_KEY);
    let prevented = dispatch_event_for(key, "click", context)?;
    if !prevented {
        if let Some(host) = Host::from_context(context) {
            run_default_action(key, &host, context);
        }
    }
    Ok(JsValue::undefined())
}

fn element_focus(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let key = node_raw_from_this(this, context).unwrap_or(WINDOW_LISTENER_KEY);
    if key != WINDOW_LISTENER_KEY {
        let _ = dispatch_event_for(key, "focus", context);
    }
    Ok(JsValue::undefined())
}

fn run_load_events(context: &mut Context, errors: &mut Vec<String>) {
    let events = ["domcontentloaded", "load"];
    for event in events {
        if let Err(error) = dispatch_event_for(WINDOW_LISTENER_KEY, event, context) {
            errors.push(format_js_error(&error));
        }
    }
}

fn run_timers(context: &mut Context, host: &Host, errors: &mut Vec<String>) {
    let mut runs = 0usize;
    while runs < MAX_TIMER_RUNS {
        let next = host.timers.borrow_mut().pop();
        let Some(callback) = next else {
            break;
        };
        runs += 1;
        if let Err(error) = callback.call(&JsValue::undefined(), &[], context) {
            errors.push(format_js_error(&error));
        }
    }
}

fn drain_jobs(context: &mut Context, errors: &mut Vec<String>) {
    if let Err(error) = context.run_jobs() {
        errors.push(format_js_error(&error));
    }
}

fn window_onload_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let host = Host::from_context(context);
    Ok(host
        .and_then(|host| host.onload.borrow().last().cloned())
        .map(JsValue::from)
        .unwrap_or_else(JsValue::undefined))
}

fn window_onload_set(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let callback = args.first().and_then(|value| value.as_object());
    if let Some(host) = Host::from_context(context) {
        let mut onload = host.onload.borrow_mut();
        onload.clear();
        if let Some(callback) = callback {
            onload.push(callback);
        } else {
            onload.clear();
        }
    }
    Ok(JsValue::undefined())
}

fn document_get_element_by_id(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(id) = arg_string(args, 0, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let found = {
        let document = host.document.borrow();
        find_element(&document, document.root(), &id)
    };
    Ok(found
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}

fn document_get_elements_by_tag_name(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let found = {
        let document = host.document.borrow();
        find_by_tag(&document, document.root(), &name)
    };
    Ok(wrap_nodes(&found, context))
}

fn document_get_elements_by_class_name(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let found = {
        let document = host.document.borrow();
        find_by_class(&document, document.root(), &name)
    };
    Ok(wrap_nodes(&found, context))
}

fn document_query_selector(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let selector = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let found = {
        let document = host.document.borrow();
        find_by_selector(&document, document.root(), &selector)
            .into_iter()
            .next()
    };
    Ok(found
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}

fn document_query_selector_all(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let selector = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let found = {
        let document = host.document.borrow();
        find_by_selector(&document, document.root(), &selector)
    };
    Ok(wrap_nodes(&found, context))
}

fn element_query_selector(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let selector = arg_string(args, 0, context).unwrap_or_default();
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let found = {
        let document = host.document.borrow();
        find_by_selector(&document, NodeId(raw), &selector)
            .into_iter()
            .next()
    };
    Ok(found
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}

fn element_query_selector_all(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let selector = arg_string(args, 0, context).unwrap_or_default();
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let found = {
        let document = host.document.borrow();
        find_by_selector(&document, NodeId(raw), &selector)
    };
    Ok(wrap_nodes(&found, context))
}

fn document_create_element(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let created = host
        .document
        .borrow_mut()
        .create_html_element(&name.to_ascii_lowercase());
    Ok(wrap_node(created, context))
}

fn document_create_text_node(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let text = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let created = host.document.borrow_mut().create_text(&text);
    Ok(wrap_node(created, context))
}

fn document_create_comment(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let text = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let created = host.document.borrow_mut().create_comment(&text);
    Ok(wrap_node(created, context))
}

fn node_append_child(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (Some(parent_raw), Some(child_raw)) = (
        node_raw_from_this(this, context),
        args.first()
            .and_then(|value| value.as_object())
            .and_then(|object| node_raw_from_object(&object, context)),
    ) else {
        return Ok(args.first().cloned().unwrap_or_else(JsValue::undefined));
    };
    if let Some(host) = Host::from_context(context) {
        host.invalidate();
        host.document
            .borrow_mut()
            .append_child(NodeId(parent_raw), NodeId(child_raw));
    }
    Ok(args.first().cloned().unwrap_or_else(JsValue::undefined))
}

fn node_remove_child(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(child_raw) = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context))
    else {
        return Ok(JsValue::undefined());
    };
    if let Some(host) = Host::from_context(context) {
        host.invalidate();
        host.document.borrow_mut().detach(NodeId(child_raw));
    }
    Ok(args.first().cloned().unwrap_or_else(JsValue::undefined))
}

fn node_insert_before(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(parent_raw) = node_raw_from_this(this, context) else {
        return Ok(args.first().cloned().unwrap_or_else(JsValue::undefined));
    };
    let Some(new_raw) = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context))
    else {
        return Ok(args.first().cloned().unwrap_or_else(JsValue::undefined));
    };
    let reference = args
        .get(1)
        .filter(|value| !value.is_null_or_undefined())
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context));
    if let Some(host) = Host::from_context(context) {
        host.invalidate();
        let mut document = host.document.borrow_mut();
        if let Some(reference) = reference {
            document.insert_before(NodeId(parent_raw), NodeId(new_raw), Some(NodeId(reference)));
        } else {
            document.append_child(NodeId(parent_raw), NodeId(new_raw));
        }
    }
    Ok(args.first().cloned().unwrap_or_else(JsValue::undefined))
}

fn node_replace_child(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(parent_raw) = node_raw_from_this(this, context) else {
        return Ok(args.get(1).cloned().unwrap_or_else(JsValue::undefined));
    };
    let new_raw = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context));
    let old_raw = args
        .get(1)
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context));
    if let (Some(new_raw), Some(old_raw)) = (new_raw, old_raw) {
        if let Some(host) = Host::from_context(context) {
            host.invalidate();
            let mut document = host.document.borrow_mut();
            document.insert_before(NodeId(parent_raw), NodeId(new_raw), Some(NodeId(old_raw)));
            document.detach(NodeId(old_raw));
        }
    }
    Ok(args.get(1).cloned().unwrap_or_else(JsValue::undefined))
}

fn node_remove(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if let Some(raw) = node_raw_from_this(this, context) {
        if let Some(host) = Host::from_context(context) {
            host.invalidate();
            host.document.borrow_mut().detach(NodeId(raw));
        }
    }
    Ok(JsValue::undefined())
}

fn node_clone_node(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let deep = args.first().map(|value| value.to_boolean()).unwrap_or(false);
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let cloned = {
        let mut document = host.document.borrow_mut();
        clone_subtree(NodeId(raw), &mut document, deep)
    };
    Ok(cloned
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}

fn element_get_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    Ok(attr_of(raw, &name.to_ascii_lowercase(), &host)
        .map(|value| JsValue::from(JsString::from(value)))
        .unwrap_or_else(JsValue::null))
}

fn element_set_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 1, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        set_attr_of(raw, &name.to_ascii_lowercase(), &value, &host);
    }
    Ok(JsValue::undefined())
}

fn element_remove_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::undefined());
    };
    if let Some(host) = Host::from_context(context) {
        remove_attr_of(raw, &name.to_ascii_lowercase(), &host);
    }
    Ok(JsValue::undefined())
}

fn element_has_attribute(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(false));
    };
    Ok(JsValue::from(has_attr_of(
        raw,
        &name.to_ascii_lowercase(),
        &host,
    )))
}

fn node_type_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let node_type = match node_kind_of(raw, &host) {
        Some(NodeKind::Element(_)) => 1,
        Some(NodeKind::Text(_)) => 3,
        Some(NodeKind::Comment(_)) => 8,
        Some(NodeKind::Document) => 9,
        Some(NodeKind::DocumentType(_)) => 10,
        Some(NodeKind::DocumentFragment) => 11,
        _ => 0,
    };
    Ok(JsValue::from(node_type))
}

fn node_name_of(raw: u32, host: &Host) -> String {
    let document = host.document.borrow();
    match document.kind(NodeId(raw)) {
        Some(NodeKind::Element(element)) => {
            document.resolve(element.name).to_ascii_uppercase()
        }
        Some(NodeKind::Text(_)) => "#text".to_owned(),
        Some(NodeKind::Comment(_)) => "#comment".to_owned(),
        Some(NodeKind::Document) => "#document".to_owned(),
        _ => String::new(),
    }
}

fn node_name_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    Ok(JsValue::from(JsString::from(node_name_of(raw, &host))))
}

fn tag_name_of(raw: u32, host: &Host) -> String {
    let document = host.document.borrow();
    match document.kind(NodeId(raw)) {
        Some(NodeKind::Element(element)) => document.resolve(element.name).to_ascii_uppercase(),
        _ => String::new(),
    }
}

fn tag_name_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    Ok(JsValue::from(JsString::from(tag_name_of(raw, &host))))
}

fn attribute_property_get(
    this: &JsValue,
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    Ok(attr_of(raw, name, &host)
        .map(|value| JsValue::from(JsString::from(value)))
        .unwrap_or_else(|| JsValue::from(JsString::from(""))))
}

fn attribute_property_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 0, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        set_attr_of(raw, name, &value, &host);
    }
    Ok(JsValue::undefined())
}

macro_rules! attribute_accessors {
    ($(($get:ident, $set:ident, $css:literal)),* $(,)?) => {
        $(
            fn $get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
                attribute_property_get(this, context, $css)
            }
            fn $set(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
                attribute_property_set(this, args, context, $css)
            }
        )*
    };
}

attribute_accessors!(
    (attribute_get_href, href_set, "href"),
    (attribute_get_src, src_set, "src"),
    (attribute_get_type, type_set, "type"),
    (attribute_get_title, title_set, "title"),
    (attribute_get_alt, alt_set, "alt"),
    (attribute_get_name, name_set, "name"),
    (attribute_get_placeholder, placeholder_set, "placeholder"),
    (id_get, id_set, "id"),
    (class_name_get, class_name_set, "class"),
);

fn control_value_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    if let Some(value) = host.control_values.borrow().get(&raw) {
        return Ok(JsValue::from(JsString::from(value.as_str())));
    }
    let document = host.document.borrow();
    let tag = document
        .local_name(NodeId(raw))
        .unwrap_or("")
        .to_ascii_lowercase();
    let value = match tag.as_str() {
        "textarea" => text_content_of(NodeId(raw), &document),
        "select" => select_value(&document, NodeId(raw)),
        _ => document.attribute(NodeId(raw), "value").unwrap_or("").to_owned(),
    };
    Ok(JsValue::from(JsString::from(value)))
}

fn control_value_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 0, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        host.control_values.borrow_mut().insert(raw, value);
        host.invalidate();
    }
    Ok(JsValue::undefined())
}

fn bool_attribute_get(
    this: &JsValue,
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(false));
    };
    Ok(JsValue::from(has_attr_of(raw, name, &host)))
}

fn bool_attribute_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let enabled = args.first().map(|value| value.to_boolean()).unwrap_or(false);
    if let Some(host) = Host::from_context(context) {
        if enabled {
            set_attr_of(raw, name, name, &host);
        } else {
            remove_attr_of(raw, name, &host);
        }
    }
    Ok(JsValue::undefined())
}

fn checked_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    bool_attribute_get(this, context, "checked")
}

fn checked_set(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    bool_attribute_set(this, args, context, "checked")
}

fn disabled_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    bool_attribute_get(this, context, "disabled")
}

fn disabled_set(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    bool_attribute_set(this, args, context, "disabled")
}

fn hidden_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    bool_attribute_get(this, context, "hidden")
}

fn text_content_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let text = {
        let document = host.document.borrow();
        text_content_of(NodeId(raw), &document)
    };
    Ok(JsValue::from(JsString::from(text)))
}

fn text_content_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let text = arg_string(args, 0, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        host.invalidate();
        let mut document = host.document.borrow_mut();
        let node = NodeId(raw);
        if let Some(NodeKind::Text(existing)) = document.get_mut(node).map(|data| &mut data.kind) {
            *existing = text;
            return Ok(JsValue::undefined());
        }
        let children: Vec<NodeId> = document.children(node).collect();
        for child in children {
            document.remove(child);
        }
        let text_node = document.create_text(&text);
        document.append_child(node, text_node);
    }
    Ok(JsValue::undefined())
}

fn inner_html_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    Ok(JsValue::from(JsString::from(inner_html_of(raw, &host))))
}

fn inner_html_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let html = arg_string(args, 0, context).unwrap_or_default();
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let parsed = apricus_html::parse_document(&format!("<!doctype html><body>{html}</body>"), false);
    host.invalidate();
    let mut document = host.document.borrow_mut();
    let node = NodeId(raw);
    if !document.contains(node) {
        return Ok(JsValue::undefined());
    }
    let children: Vec<NodeId> = document.children(node).collect();
    for child in children {
        document.remove(child);
    }
    let body = {
        let mut found = None;
        for candidate in parsed.descendants_inclusive(parsed.root()) {
            if parsed.is_html_element_named(candidate, "body") {
                found = Some(candidate);
                break;
            }
        }
        found
    };
    if let Some(body) = body {
        for child in parsed.children(body) {
            import_node(&parsed, child, &mut document, node);
        }
    }
    Ok(JsValue::undefined())
}

fn outer_html_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let html = {
        let document = host.document.borrow();
        let mut output = String::new();
        serialize_node(NodeId(raw), &document, &mut output);
        output
    };
    Ok(JsValue::from(JsString::from(html)))
}

fn style_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Ok(object) = build_style_object(raw, context) else {
        return Ok(JsValue::null());
    };
    Ok(object.into())
}

fn is_computed_style(this: &JsValue, context: &mut Context) -> bool {
    this.as_object()
        .and_then(|object| object.get(js_string!("__apricus_computed"), context).ok())
        .map(|value| value.to_boolean())
        .unwrap_or(false)
}

fn style_css_text_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if is_computed_style(this, context) {
        return Ok(JsValue::from(JsString::from("")));
    }
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    Ok(JsValue::from(JsString::from(
        attr_of(raw, "style", &host).unwrap_or_default(),
    )))
}

fn style_css_text_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if is_computed_style(this, context) {
        return Ok(JsValue::undefined());
    }
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 0, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        set_attr_of(raw, "style", &value, &host);
    }
    Ok(JsValue::undefined())
}

fn read_inline_declarations(raw: u32, host: &Host) -> Vec<(String, String)> {
    let Some(style) = attr_of(raw, "style", host) else {
        return Vec::new();
    };
    parse_inline_style(&style)
        .into_iter()
        .map(|declaration| {
            let value = if declaration.important {
                format!("{} !important", declaration.value)
            } else {
                declaration.value
            };
            (declaration.name.to_ascii_lowercase(), value)
        })
        .collect()
}

fn write_inline_declarations(raw: u32, declarations: &[(String, String)], host: &Host) {
    let mut text = String::new();
    for (name, value) in declarations {
        text.push_str(name);
        text.push_str(": ");
        text.push_str(value);
        text.push_str("; ");
    }
    let text = text.trim().to_owned();
    if text.is_empty() {
        remove_attr_of(raw, "style", host);
    } else {
        set_attr_of(raw, "style", &text, host);
    }
}

fn style_property_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
    css_name: &str,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    if is_computed_style(this, context) {
        let snapshot = layout_snapshot(&host);
        let value = snapshot.styles.property(NodeId(raw), css_name);
        return Ok(JsValue::from(JsString::from(value)));
    }
    let declarations = read_inline_declarations(raw, &host);
    let value = declarations
        .into_iter()
        .rev()
        .find(|(name, _)| name == css_name)
        .map(|(_, value)| value)
        .unwrap_or_default();
    Ok(JsValue::from(JsString::from(value)))
}

fn style_property_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
    css_name: &str,
) -> JsResult<JsValue> {
    if is_computed_style(this, context) {
        return Ok(JsValue::undefined());
    }
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 0, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        let mut declarations = read_inline_declarations(raw, &host);
        declarations.retain(|(name, _)| name != css_name);
        if !value.trim().is_empty() {
            declarations.push((css_name.to_owned(), value));
        }
        write_inline_declarations(raw, &declarations, &host);
    }
    Ok(JsValue::undefined())
}

fn style_set_property(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if is_computed_style(this, context) {
        return Ok(JsValue::undefined());
    }
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::undefined());
    };
    let css_name = camel_to_kebab(&name);
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 1, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        let mut declarations = read_inline_declarations(raw, &host);
        declarations.retain(|(name, _)| name != &css_name);
        if !value.trim().is_empty() {
            declarations.push((css_name, value));
        }
        write_inline_declarations(raw, &declarations, &host);
    }
    Ok(JsValue::undefined())
}

fn style_get_property(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    style_property_get(this, args, context, &camel_to_kebab(&name))
}

fn camel_to_kebab(name: &str) -> String {
    let mut output = String::new();
    for character in name.chars() {
        if character.is_ascii_uppercase() {
            output.push('-');
            output.push(character.to_ascii_lowercase());
        } else {
            output.push(character.to_ascii_lowercase());
        }
    }
    output
}

macro_rules! style_properties {
    ($(($get:ident, $set:ident, $js_name:literal, $css_name:literal)),* $(,)?) => {
        $(
            fn $get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
                style_property_get(this, _args, context, $css_name)
            }
            fn $set(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
                style_property_set(this, args, context, $css_name)
            }
        )*

        fn build_style_object(raw: u32, context: &mut Context) -> JsResult<JsObject> {
            let object = ObjectInitializer::new(context)
                .function(
                    NativeFunction::from_fn_ptr(style_set_property),
                    js_string!("setProperty"),
                    2,
                )
                .function(
                    NativeFunction::from_fn_ptr(style_get_property),
                    js_string!("getPropertyValue"),
                    1,
                )
                .function(
                    NativeFunction::from_fn_ptr(style_remove_property),
                    js_string!("removeProperty"),
                    1,
                )
                .build();
            set_node_marker(&object, raw, context)?;
            define_accessor(&object, "cssText", style_css_text_get, Some(style_css_text_set), context)?;
            $(
                define_accessor(&object, $js_name, $get, Some($set), context)?;
            )*
            Ok(object)
        }
    };
}

style_properties!(
    (s_display_get, s_display_set, "display", "display"),
    (s_color_get, s_color_set, "color", "color"),
    (s_background_color_get, s_background_color_set, "backgroundColor", "background-color"),
    (s_background_get, s_background_set, "background", "background"),
    (s_width_get, s_width_set, "width", "width"),
    (s_height_get, s_height_set, "height", "height"),
    (s_min_width_get, s_min_width_set, "minWidth", "min-width"),
    (s_min_height_get, s_min_height_set, "minHeight", "min-height"),
    (s_max_width_get, s_max_width_set, "maxWidth", "max-width"),
    (s_max_height_get, s_max_height_set, "maxHeight", "max-height"),
    (s_margin_get, s_margin_set, "margin", "margin"),
    (s_margin_top_get, s_margin_top_set, "marginTop", "margin-top"),
    (s_margin_right_get, s_margin_right_set, "marginRight", "margin-right"),
    (s_margin_bottom_get, s_margin_bottom_set, "marginBottom", "margin-bottom"),
    (s_margin_left_get, s_margin_left_set, "marginLeft", "margin-left"),
    (s_padding_get, s_padding_set, "padding", "padding"),
    (s_padding_top_get, s_padding_top_set, "paddingTop", "padding-top"),
    (s_padding_right_get, s_padding_right_set, "paddingRight", "padding-right"),
    (s_padding_bottom_get, s_padding_bottom_set, "paddingBottom", "padding-bottom"),
    (s_padding_left_get, s_padding_left_set, "paddingLeft", "padding-left"),
    (s_border_get, s_border_set, "border", "border"),
    (s_border_top_get, s_border_top_set, "borderTop", "border-top"),
    (s_border_right_get, s_border_right_set, "borderRight", "border-right"),
    (s_border_bottom_get, s_border_bottom_set, "borderBottom", "border-bottom"),
    (s_border_left_get, s_border_left_set, "borderLeft", "border-left"),
    (s_border_color_get, s_border_color_set, "borderColor", "border-color"),
    (s_border_width_get, s_border_width_set, "borderWidth", "border-width"),
    (s_border_style_get, s_border_style_set, "borderStyle", "border-style"),
    (s_border_radius_get, s_border_radius_set, "borderRadius", "border-radius"),
    (s_font_size_get, s_font_size_set, "fontSize", "font-size"),
    (s_font_weight_get, s_font_weight_set, "fontWeight", "font-weight"),
    (s_font_family_get, s_font_family_set, "fontFamily", "font-family"),
    (s_font_style_get, s_font_style_set, "fontStyle", "font-style"),
    (s_line_height_get, s_line_height_set, "lineHeight", "line-height"),
    (s_letter_spacing_get, s_letter_spacing_set, "letterSpacing", "letter-spacing"),
    (s_text_align_get, s_text_align_set, "textAlign", "text-align"),
    (s_text_decoration_get, s_text_decoration_set, "textDecoration", "text-decoration"),
    (s_text_transform_get, s_text_transform_set, "textTransform", "text-transform"),
    (s_white_space_get, s_white_space_set, "whiteSpace", "white-space"),
    (s_position_get, s_position_set, "position", "position"),
    (s_top_get, s_top_set, "top", "top"),
    (s_right_get, s_right_set, "right", "right"),
    (s_bottom_get, s_bottom_set, "bottom", "bottom"),
    (s_left_get, s_left_set, "left", "left"),
    (s_visibility_get, s_visibility_set, "visibility", "visibility"),
    (s_opacity_get, s_opacity_set, "opacity", "opacity"),
    (s_overflow_get, s_overflow_set, "overflow", "overflow"),
    (s_z_index_get, s_z_index_set, "zIndex", "z-index"),
    (s_cursor_get, s_cursor_set, "cursor", "cursor"),
    (s_float_get, s_float_set, "cssFloat", "float"),
    (s_clear_get, s_clear_set, "clear", "clear"),
    (s_box_sizing_get, s_box_sizing_set, "boxSizing", "box-sizing"),
    (s_vertical_align_get, s_vertical_align_set, "verticalAlign", "vertical-align"),
    (s_list_style_get, s_list_style_set, "listStyle", "list-style"),
    (s_outline_get, s_outline_set, "outline", "outline"),
);

fn style_remove_property(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = arg_string(args, 0, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let css_name = camel_to_kebab(&name);
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let previous = style_property_get(this, args, context, &css_name)?;
    let mut declarations = read_inline_declarations(raw, &host);
    declarations.retain(|(name, _)| name != &css_name);
    write_inline_declarations(raw, &declarations, &host);
    Ok(previous)
}

fn class_list_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    Ok(build_class_list_object(raw, context)?.into())
}

fn build_class_list_object(raw: u32, context: &mut Context) -> JsResult<JsObject> {
    let object = ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(class_list_add),
            js_string!("add"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(class_list_remove),
            js_string!("remove"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(class_list_toggle),
            js_string!("toggle"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(class_list_contains),
            js_string!("contains"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(class_list_item),
            js_string!("item"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(class_list_replace),
            js_string!("replace"),
            2,
        )
        .build();
    set_node_marker(&object, raw, context)?;
    define_accessor(&object, "length", class_list_length_get, None, context)?;
    Ok(object)
}

fn class_tokens(raw: u32, context: &mut Context) -> Vec<String> {
    Host::from_context(context)
        .and_then(|host| attr_of(raw, "class", &host))
        .map(|class| {
            class
                .split_ascii_whitespace()
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn write_class_tokens(raw: u32, tokens: &[String], context: &mut Context) {
    if let Some(host) = Host::from_context(context) {
        set_attr_of(raw, "class", &tokens.join(" "), &host);
    }
}

fn class_list_add(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let mut tokens = class_tokens(raw, context);
    let mut changed = false;
    for index in 0..args.len() {
        for token in arg_string(args, index, context)
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
        {
            if !tokens.contains(&token) {
                tokens.push(token);
                changed = true;
            }
        }
    }
    if changed {
        write_class_tokens(raw, &tokens, context);
    }
    Ok(JsValue::undefined())
}

fn class_list_remove(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let remove: Vec<String> = (0..args.len())
        .filter_map(|index| arg_string(args, index, context))
        .flat_map(|value| {
            value
                .split_ascii_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    let before = class_tokens(raw, context);
    let tokens: Vec<String> = before
        .iter()
        .filter(|token| !remove.contains(token))
        .cloned()
        .collect();
    if tokens.len() != before.len() {
        write_class_tokens(raw, &tokens, context);
    }
    Ok(JsValue::undefined())
}

fn class_list_toggle(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(token) = arg_string(args, 0, context) else {
        return Ok(JsValue::from(false));
    };
    let mut tokens = class_tokens(raw, context);
    let present = tokens.contains(&token);
    let add = match args.get(1) {
        Some(value) => value.to_boolean(),
        _ => !present,
    };
    if add && !present {
        tokens.push(token);
        write_class_tokens(raw, &tokens, context);
    } else if !add && present {
        tokens.retain(|item| item != &token);
        write_class_tokens(raw, &tokens, context);
    }
    Ok(JsValue::from(add))
}

fn class_list_contains(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(false));
    };
    let token = arg_string(args, 0, context).unwrap_or_default();
    Ok(JsValue::from(class_tokens(raw, context).contains(&token)))
}

fn class_list_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let index = args
        .first()
        .and_then(|value| value.to_number(context).ok())
        .unwrap_or(0.0);
    if index < 0.0 || !index.is_finite() {
        return Ok(JsValue::null());
    }
    let tokens = class_tokens(raw, context);
    Ok(tokens
        .get(index as usize)
        .map(|token| JsValue::from(JsString::from(token.as_str())))
        .unwrap_or_else(JsValue::null))
}

fn class_list_replace(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(old) = arg_string(args, 0, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(new) = arg_string(args, 1, context) else {
        return Ok(JsValue::from(false));
    };
    let mut tokens = class_tokens(raw, context);
    let Some(position) = tokens.iter().position(|token| token == &old) else {
        return Ok(JsValue::from(false));
    };
    if old == new {
        return Ok(JsValue::from(true));
    }
    if tokens.contains(&new) {
        tokens.remove(position);
    } else {
        tokens[position] = new;
    }
    write_class_tokens(raw, &tokens, context);
    Ok(JsValue::from(true))
}

fn class_list_length_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let count = node_raw_from_this(this, context)
        .map(|raw| class_tokens(raw, context).len())
        .unwrap_or(0);
    Ok(JsValue::from(count as f64))
}

#[cfg(test)]
mod job_executor_tests {
    use super::*;

    #[test]
    fn job_drain_budget_preserves_queued_promise_jobs() {
        let mut context = Context::builder()
            .job_executor(Rc::new(BoundedJobExecutor::default()))
            .build()
            .expect("test context should build");
        context
            .eval(Source::from_bytes(
                "globalThis.count = 0; \
                 function enqueueNext() { \
                   globalThis.count++; \
                   if (globalThis.count < 1100) Promise.resolve().then(enqueueNext); \
                 } \
                 Promise.resolve().then(enqueueNext);",
            ))
            .unwrap();

        context.run_jobs().unwrap();
        let count = context
            .eval(Source::from_bytes("globalThis.count"))
            .unwrap()
            .to_number(&mut context)
            .unwrap();
        assert_eq!(count, MAX_JOBS_PER_DRAIN as f64);

        context.run_jobs().unwrap();
        let count = context
            .eval(Source::from_bytes("globalThis.count"))
            .unwrap()
            .to_number(&mut context)
            .unwrap();
        assert_eq!(count, 1100.0);
    }
}

fn build_storage_object(context: &mut Context, kind: &str) -> JsResult<JsObject> {
    let object = ObjectInitializer::new(context)
        .function(
            NativeFunction::from_fn_ptr(storage_get_item),
            js_string!("getItem"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(storage_set_item),
            js_string!("setItem"),
            2,
        )
        .function(
            NativeFunction::from_fn_ptr(storage_remove_item),
            js_string!("removeItem"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(storage_clear),
            js_string!("clear"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(storage_key),
            js_string!("key"),
            1,
        )
        .build();
    object.define_property_or_throw(
        js_string!("__apricus_storage"),
        PropertyDescriptor::builder()
            .value(JsString::from(kind))
            .writable(false)
            .enumerable(false)
            .configurable(false)
            .build(),
        context,
    )?;
    define_accessor(&object, "length", storage_length_get, None, context)?;
    Ok(object)
}

fn storage_kind(this: &JsValue, context: &mut Context) -> Option<String> {
    let object = this.as_object()?;
    let value = object
        .get(js_string!("__apricus_storage"), context)
        .ok()?;
    value.as_string().map(|text| text.to_std_string_escaped())
}

fn storage_map(host: &Host, kind: &str) -> Rc<RefCell<HashMap<String, String>>> {
    if kind == "session" {
        Rc::clone(&host.session_storage)
    } else {
        Rc::clone(&host.local_storage)
    }
}

fn storage_get_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(kind) = storage_kind(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let Some(key) = arg_string(args, 0, context) else {
        return Ok(JsValue::null());
    };
    let value = storage_map(&host, &kind).borrow().get(&key).cloned();
    Ok(value
        .map(|item| JsValue::from(JsString::from(item.as_str())))
        .unwrap_or_else(JsValue::null))
}

fn storage_set_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(kind) = storage_kind(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let Some(key) = arg_string(args, 0, context) else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 1, context).unwrap_or_default();
    storage_map(&host, &kind).borrow_mut().insert(key, value);
    Ok(JsValue::undefined())
}

fn storage_remove_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(kind) = storage_kind(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    if let Some(key) = arg_string(args, 0, context) {
        storage_map(&host, &kind).borrow_mut().remove(&key);
    }
    Ok(JsValue::undefined())
}

fn storage_clear(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if let (Some(kind), Some(host)) = (storage_kind(this, context), Host::from_context(context)) {
        storage_map(&host, &kind).borrow_mut().clear();
    }
    Ok(JsValue::undefined())
}

fn storage_key(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(kind) = storage_kind(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let index = args
        .first()
        .and_then(|value| value.to_number(context).ok())
        .unwrap_or(-1.0);
    if index < 0.0 || !index.is_finite() {
        return Ok(JsValue::null());
    }
    let map = storage_map(&host, &kind);
    let mut keys: Vec<String> = map.borrow().keys().cloned().collect();
    keys.sort();
    Ok(keys
        .get(index as usize)
        .map(|key| JsValue::from(JsString::from(key.as_str())))
        .unwrap_or_else(JsValue::null))
}

fn storage_length_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let count = match (storage_kind(this, context), Host::from_context(context)) {
        (Some(kind), Some(host)) => storage_map(&host, &kind).borrow().len(),
        _ => 0,
    };
    Ok(JsValue::from(count as f64))
}

fn window_inner_width_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let width = Host::from_context(context)
        .map(|host| host.viewport.get().width)
        .unwrap_or(0.0);
    Ok(JsValue::from(width))
}

fn window_inner_height_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let height = Host::from_context(context)
        .map(|host| host.viewport.get().height)
        .unwrap_or(0.0);
    Ok(JsValue::from(height))
}

fn window_dpr_get(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(1.0))
}

fn document_cookie_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = Host::from_context(context)
        .map(|host| host.cookie.borrow().clone())
        .unwrap_or_default();
    Ok(JsValue::from(JsString::from(value.as_str())))
}

fn document_cookie_set(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let Some(raw) = arg_string(args, 0, context) else {
        return Ok(JsValue::undefined());
    };
    let pair = raw.split(';').next().unwrap_or("").trim();
    if pair.is_empty() {
        return Ok(JsValue::undefined());
    }
    let name = pair.split('=').next().unwrap_or("").trim();
    let mut cookie = host.cookie.borrow_mut();
    let kept: Vec<&str> = cookie
        .split(';')
        .map(str::trim)
        .filter(|item| {
            !item.is_empty() && item.split('=').next().unwrap_or("").trim() != name
        })
        .collect();
    *cookie = if kept.is_empty() {
        pair.to_owned()
    } else {
        format!("{}; {}", kept.join("; "), pair)
    };
    Ok(JsValue::undefined())
}

fn selector_matches(raw: u32, selector: &str, host: &Host) -> bool {
    let Ok(list) = SelectorList::parse(selector) else {
        return false;
    };
    let document = host.document.borrow();
    let node = NodeId(raw);
    document.contains(node)
        && document.element(node).is_some()
        && list.matches(&document, node)
}

fn element_matches(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (Some(raw), Some(selector), Some(host)) = (
        node_raw_from_this(this, context),
        arg_string(args, 0, context),
        Host::from_context(context),
    ) else {
        return Ok(JsValue::from(false));
    };
    Ok(JsValue::from(selector_matches(raw, &selector, &host)))
}

fn element_closest(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let (Some(raw), Some(selector), Some(host)) = (
        node_raw_from_this(this, context),
        arg_string(args, 0, context),
        Host::from_context(context),
    ) else {
        return Ok(JsValue::null());
    };
    let mut current = Some(NodeId(raw));
    while let Some(node) = current {
        if selector_matches(node.raw(), &selector, &host) {
            return Ok(wrap_node(node, context));
        }
        current = {
            let document = host.document.borrow();
            document
                .contains(node)
                .then(|| document.parent(node))
                .flatten()
                .filter(|parent| {
                    document
                        .element(*parent)
                        .is_some()
                })
        };
    }
    Ok(JsValue::null())
}

fn element_contains(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(false));
    };
    let Some(other) = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context))
    else {
        return Ok(JsValue::from(false));
    };
    if raw == other {
        return Ok(JsValue::from(true));
    }
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(false));
    };
    let document = host.document.borrow();
    let target = NodeId(other);
    if !document.contains(target) {
        return Ok(JsValue::from(false));
    }
    let mut current = document.parent(target);
    let owner = NodeId(raw);
    while let Some(node) = current {
        if node == owner {
            return Ok(JsValue::from(true));
        }
        current = document.parent(node);
    }
    Ok(JsValue::from(false))
}

fn element_get_elements_by_class_name(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let names = arg_string(args, 0, context).unwrap_or_default();
    let found = {
        let document = host.document.borrow();
        let root = NodeId(raw);
        if document.contains(root) {
            find_by_class(&document, root, &names)
        } else {
            Vec::new()
        }
    };
    Ok(wrap_nodes(&found, context))
}

fn children_get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let children = element_children_of(raw, &host);
    Ok(wrap_nodes(&children, context))
}

fn child_nodes_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::undefined());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::undefined());
    };
    let children = all_children_of(raw, &host);
    Ok(wrap_nodes(&children, context))
}

fn parent_node_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let parent = {
        let document = host.document.borrow();
        let node = NodeId(raw);
        if document.contains(node) {
            document.parent(node)
        } else {
            None
        }
    };
    Ok(parent
        .filter(|parent| matches!(node_kind_of(parent.raw(), &host), Some(NodeKind::Element(_))))
        .map(|parent| wrap_node(parent, context))
        .unwrap_or_else(JsValue::null))
}

fn first_child_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    sibling_or_child(this, context, ChildLink::First)
}

fn last_child_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    sibling_or_child(this, context, ChildLink::Last)
}

fn next_sibling_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    sibling_or_child(this, context, ChildLink::Next)
}

fn previous_sibling_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    sibling_or_child(this, context, ChildLink::Previous)
}

enum ChildLink {
    First,
    Last,
    Next,
    Previous,
}

fn sibling_or_child(
    this: &JsValue,
    context: &mut Context,
    link: ChildLink,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let found = {
        let document = host.document.borrow();
        let node = NodeId(raw);
        if !document.contains(node) {
            None
        } else {
            match link {
                ChildLink::First => document.first_child(node),
                ChildLink::Last => document.last_child(node),
                ChildLink::Next => document.next_sibling(node),
                ChildLink::Previous => document.prev_sibling(node),
            }
        }
    };
    Ok(found
        .map(|found| wrap_node(found, context))
        .unwrap_or_else(JsValue::null))
}

fn document_element_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let found = {
        let document = host.document.borrow();
        find_by_tag(&document, document.root(), "html")
            .into_iter()
            .next()
    };
    Ok(found
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}

fn document_head_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    document_special_get("head", context)
}

fn document_body_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    document_special_get("body", context)
}

fn document_special_get(name: &str, context: &mut Context) -> JsResult<JsValue> {
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let found = {
        let document = host.document.borrow();
        let html = find_by_tag(&document, document.root(), "html")
            .into_iter()
            .next();
        html.and_then(|html| {
            document
                .descendants(html)
                .find(|node| document.is_html_element_named(*node, name))
        })
    };
    Ok(found
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}

fn document_body_set(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if let Some(raw) = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context))
    {
        if let Some(host) = Host::from_context(context) {
            host.invalidate();
            let mut document = host.document.borrow_mut();
            let html = find_by_tag(&document, document.root(), "html")
                .into_iter()
                .next();
            if let Some(html) = html {
                let old = document
                    .descendants(html)
                    .find(|node| document.is_html_element_named(*node, "body"));
                if let Some(old) = old {
                    document.remove(old);
                }
                document.append_child(html, NodeId(raw));
            }
        }
    }
    Ok(JsValue::undefined())
}

fn document_title_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(JsString::from("")));
    };
    let title = {
        let document = host.document.borrow();
        document
            .descendants_inclusive(document.root())
            .find(|node| {
                document
                    .element(*node)
                    .is_some_and(|element| {
                        element.namespace == Namespace::Html
                            && document.resolve(element.name).eq_ignore_ascii_case("title")
                    })
            })
            .map(|node| text_content_of(node, &document))
            .unwrap_or_default()
    };
    Ok(JsValue::from(JsString::from(title)))
}

fn document_title_set(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let title = arg_string(args, 0, context).unwrap_or_default();
    if let Some(host) = Host::from_context(context) {
        host.invalidate();
        let mut document = host.document.borrow_mut();
        let existing = document
            .descendants_inclusive(document.root())
            .find(|node| {
                document
                    .element(*node)
                    .is_some_and(|element| {
                        element.namespace == Namespace::Html
                            && document.resolve(element.name).eq_ignore_ascii_case("title")
                    })
            });
        if let Some(existing) = existing {
            let children: Vec<NodeId> = document.children(existing).collect();
            for child in children {
                document.remove(child);
            }
            let text = document.create_text(&title);
            document.append_child(existing, text);
        } else {
            let head = document
                .descendants_inclusive(document.root())
                .find(|node| document.is_html_element_named(*node, "head"));
            if let Some(head) = head {
                let title_node = document.create_element("title", Namespace::Html);
                let text = document.create_text(&title);
                document.append_child(title_node, text);
                document.append_child(head, title_node);
            }
        }
    }
    Ok(JsValue::undefined())
}

fn document_ready_state_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let _ = context;
    Ok(JsValue::from(JsString::from("complete")))
}

fn document_default_view_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(context.global_object().into())
}

fn encode_uri_component(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let text = arg_string(args, 0, context).unwrap_or_default();
    let mut output = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~'
            | b'*' | b'\'' | b'(' | b')' => output.push(*byte as char),
            _ => output.push_str(&format!("%{:02X}", byte)),
        }
    }
    Ok(JsValue::from(JsString::from(output)))
}

fn decode_uri_component(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let text = arg_string(args, 0, context).unwrap_or_default();
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2])) {
                output.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    let decoded = String::from_utf8_lossy(&output).into_owned();
    Ok(JsValue::from(JsString::from(decoded)))
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn build_computed_style_object(raw: u32, context: &mut Context) -> JsResult<JsObject> {
    let object = build_style_object(raw, context)?;
    object.define_property_or_throw(
        js_string!("__apricus_computed"),
        PropertyDescriptor::builder()
            .value(JsValue::from(true))
            .writable(false)
            .enumerable(false)
            .configurable(false)
            .build(),
        context,
    )?;
    Ok(object)
}

fn get_computed_style(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| node_raw_from_object(&object, context))
    else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let _ = layout_snapshot(&host);
    Ok(build_computed_style_object(raw, context)?.into())
}

enum BoxMetric {
    OffsetWidth,
    OffsetHeight,
    OffsetLeft,
    OffsetTop,
    ClientWidth,
    ClientHeight,
    ClientLeft,
    ClientTop,
    ScrollWidth,
    ScrollHeight,
}

fn box_metric(this: &JsValue, context: &mut Context, metric: BoxMetric) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::from(0.0));
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::from(0.0));
    };
    let snapshot = layout_snapshot(&host);
    let Some(layout_box) = snapshot.tree.find(NodeId(raw)) else {
        return Ok(JsValue::from(0.0));
    };
    let geometry = layout_box.geometry();
    let value = match metric {
        BoxMetric::OffsetWidth => geometry.border_box.width.round(),
        BoxMetric::OffsetHeight => geometry.border_box.height.round(),
        BoxMetric::OffsetLeft => geometry.border_box.x.round(),
        BoxMetric::OffsetTop => geometry.border_box.y.round(),
        BoxMetric::ClientWidth => geometry.padding_box.width.round(),
        BoxMetric::ClientHeight => geometry.padding_box.height.round(),
        BoxMetric::ClientLeft => layout_box.used_borders().left.round(),
        BoxMetric::ClientTop => layout_box.used_borders().top.round(),
        BoxMetric::ScrollWidth => geometry
            .padding_box
            .width
            .max(geometry.content_box.width)
            .round(),
        BoxMetric::ScrollHeight => geometry
            .padding_box
            .height
            .max(geometry.content_box.height)
            .round(),
    };
    Ok(JsValue::from(value))
}

macro_rules! box_metrics {
    ($(($get:ident, $metric:ident)),* $(,)?) => {
        $(
            fn $get(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
                box_metric(this, context, BoxMetric::$metric)
            }
        )*
    };
}

box_metrics!(
    (offset_width_get, OffsetWidth),
    (offset_height_get, OffsetHeight),
    (offset_left_get, OffsetLeft),
    (offset_top_get, OffsetTop),
    (client_width_get, ClientWidth),
    (client_height_get, ClientHeight),
    (client_left_get, ClientLeft),
    (client_top_get, ClientTop),
    (scroll_width_get, ScrollWidth),
    (scroll_height_get, ScrollHeight),
);

fn rect_object(x: f64, y: f64, width: f64, height: f64, context: &mut Context) -> JsObject {
    ObjectInitializer::new(context)
        .property(js_string!("x"), JsValue::from(x), JsAttribute::all())
        .property(js_string!("y"), JsValue::from(y), JsAttribute::all())
        .property(js_string!("left"), JsValue::from(x), JsAttribute::all())
        .property(js_string!("top"), JsValue::from(y), JsAttribute::all())
        .property(
            js_string!("width"),
            JsValue::from(width),
            JsAttribute::all(),
        )
        .property(
            js_string!("height"),
            JsValue::from(height),
            JsAttribute::all(),
        )
        .property(
            js_string!("right"),
            JsValue::from(x + width),
            JsAttribute::all(),
        )
        .property(
            js_string!("bottom"),
            JsValue::from(y + height),
            JsAttribute::all(),
        )
        .build()
}

fn element_get_bounding_client_rect(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(rect_object(0.0, 0.0, 0.0, 0.0, context).into());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(rect_object(0.0, 0.0, 0.0, 0.0, context).into());
    };
    let snapshot = layout_snapshot(&host);
    let rect = snapshot
        .tree
        .find(NodeId(raw))
        .map(|layout_box| layout_box.geometry().border_box)
        .unwrap_or_default();
    Ok(rect_object(rect.x, rect.y, rect.width, rect.height, context).into())
}

fn element_get_client_rects(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsArray::from_iter(Vec::new(), context).into());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsArray::from_iter(Vec::new(), context).into());
    };
    let snapshot = layout_snapshot(&host);
    let rects = match snapshot.tree.find(NodeId(raw)) {
        Some(layout_box) => {
            let rect = layout_box.geometry().border_box;
            vec![rect_object(rect.x, rect.y, rect.width, rect.height, context).into()]
        }
        None => Vec::new(),
    };
    Ok(JsArray::from_iter(rects, context).into())
}

fn offset_parent_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(raw) = node_raw_from_this(this, context) else {
        return Ok(JsValue::null());
    };
    let Some(host) = Host::from_context(context) else {
        return Ok(JsValue::null());
    };
    let snapshot = layout_snapshot(&host);
    let parent = {
        let document = host.document.borrow();
        let mut current = document.parent(NodeId(raw));
        let mut found = None;
        while let Some(node) = current {
            if document.element(node).is_some() {
                let position = snapshot.styles.property(node, "position");
                if !position.is_empty() && position != "static" {
                    found = Some(node);
                    break;
                }
                if document.is_html_element_named(node, "body") {
                    found = Some(node);
                    break;
                }
            }
            current = document.parent(node);
        }
        found
    };
    Ok(parent
        .map(|node| wrap_node(node, context))
        .unwrap_or_else(JsValue::null))
}
