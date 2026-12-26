mod data;
mod rules;
mod tags;

use crate::tokenizer::{RawKind, State, Token as RawToken, Tokenizer, TokenizerOptions};
use apricus_dom::{Attribute, Doctype, Document, Namespace, NodeId, NodeKind, QuirksMode};
use std::collections::VecDeque;
use std::mem;
use tags::*;

pub const NESTING_LIMIT: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InsertionMode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitStatus {
    NotSplit,
    Whitespace,
    NotWhitespace,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TagKind {
    Start,
    End,
}

#[derive(Clone, Debug)]
pub struct PendingAttribute {
    pub name: String,
    pub namespace: Namespace,
    pub value: String,
}

impl PendingAttribute {
    fn new(name: String, value: String) -> Self {
        Self {
            name,
            namespace: Namespace::None,
            value,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Tag {
    pub kind: TagKind,
    pub name: String,
    pub self_closing: bool,
    pub attrs: Vec<PendingAttribute>,
}

impl Tag {
    fn end(name: &str) -> Self {
        Self {
            kind: TagKind::End,
            name: name.to_owned(),
            self_closing: false,
            attrs: Vec::new(),
        }
    }

    fn is_start(&self) -> bool {
        self.kind == TagKind::Start
    }

    fn is_end(&self) -> bool {
        self.kind == TagKind::End
    }

    fn get_attribute(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|attribute| attribute.namespace == Namespace::None && attribute.name == name)
            .map(|attribute| attribute.value.as_str())
    }

    fn equiv_modulo_attr_order(&self, other: &Tag) -> bool {
        if self.kind != other.kind || self.name != other.name {
            return false;
        }
        fn key(attribute: &PendingAttribute) -> (u8, &str, &str) {
            let rank = match attribute.namespace {
                Namespace::None => 0,
                Namespace::Html => 1,
                Namespace::Svg => 2,
                Namespace::MathMl => 3,
                Namespace::XLink => 4,
                Namespace::Xml => 5,
                Namespace::Xmlns => 6,
            };
            (rank, attribute.name.as_str(), attribute.value.as_str())
        }
        let mut left: Vec<_> = self.attrs.iter().map(key).collect();
        let mut right: Vec<_> = other.attrs.iter().map(key).collect();
        left.sort_unstable();
        right.sort_unstable();
        left == right
    }
}

#[derive(Clone, Debug)]
pub enum Token {
    Tag(Tag),
    Comment(String),
    ProcessingInstruction(String, String),
    Characters(SplitStatus, String),
    NullCharacter,
    Eof,
    Doctype {
        name: Option<String>,
        public_id: Option<String>,
        system_id: Option<String>,
        force_quirks: bool,
    },
}

#[derive(Debug)]
pub enum ProcessResult {
    Done,
    DoneAckSelfClosing,
    SplitWhitespace(String),
    Reprocess(InsertionMode, Token),
    ReprocessForeign(Token),
    Script(NodeId),
    ToPlaintext,
    ToRawData(RawKind),
}

pub enum SinkResult {
    Continue,
    ToPlaintext,
    ToRawData(RawKind),
    Script(NodeId),
}

#[derive(Clone, Debug)]
pub enum FormatEntry {
    Element(NodeId, Tag),
    Marker,
}

enum Bookmark {
    Replace(NodeId),
    InsertAfter(NodeId),
}

enum PushFlag {
    Push,
    NoPush,
}

enum InsertionChild {
    Node(NodeId),
    Text(String),
}

enum InsertionPoint {
    LastChild(NodeId),
    TableFosterParenting {
        element: NodeId,
        prev_element: NodeId,
    },
}

pub struct TreeBuilder {
    pub document: Document,
    pub mode: InsertionMode,
    pub orig_mode: Option<InsertionMode>,
    pub template_modes: Vec<InsertionMode>,
    pub pending_table_text: Vec<(SplitStatus, String)>,
    pub quirks_mode: QuirksMode,
    pub open_elems: Vec<NodeId>,
    pub active_formatting: Vec<FormatEntry>,
    pub head_elem: Option<NodeId>,
    pub form_elem: Option<NodeId>,
    pub frameset_ok: bool,
    pub ignore_lf: bool,
    pub foster_parenting: bool,
    pub context_elem: Option<NodeId>,
    pub scripting_enabled: bool,
    pub iframe_srcdoc: bool,
    pub script_runner: Option<Box<dyn FnMut(&mut Document, NodeId) -> Option<String>>>,
}

impl TreeBuilder {
    pub fn new_document(scripting_enabled: bool) -> Self {
        Self {
            document: Document::new(),
            mode: InsertionMode::Initial,
            orig_mode: None,
            template_modes: Vec::new(),
            pending_table_text: Vec::new(),
            quirks_mode: QuirksMode::NoQuirks,
            open_elems: Vec::new(),
            active_formatting: Vec::new(),
            head_elem: None,
            form_elem: None,
            frameset_ok: true,
            ignore_lf: false,
            foster_parenting: false,
            context_elem: None,
            scripting_enabled,
            iframe_srcdoc: false,
            script_runner: None,
        }
    }

    pub fn set_script_runner<F>(&mut self, runner: F)
    where
        F: FnMut(&mut Document, NodeId) -> Option<String> + 'static,
    {
        self.script_runner = Some(Box::new(runner));
    }

    pub fn new_fragment(
        context_namespace: Namespace,
        context_name: &str,
        scripting_enabled: bool,
    ) -> Self {
        let mut document = Document::new();
        let context_elem = document.create_element(context_name, context_namespace);
        let template_modes = if context_namespace == Namespace::Html && context_name == "template" {
            vec![InsertionMode::InTemplate]
        } else {
            Vec::new()
        };
        let mut builder = Self {
            document,
            mode: InsertionMode::Initial,
            orig_mode: None,
            template_modes,
            pending_table_text: Vec::new(),
            quirks_mode: QuirksMode::NoQuirks,
            open_elems: Vec::new(),
            active_formatting: Vec::new(),
            head_elem: None,
            form_elem: None,
            frameset_ok: true,
            ignore_lf: false,
            foster_parenting: false,
            context_elem: Some(context_elem),
            scripting_enabled,
            iframe_srcdoc: false,
            script_runner: None,
        };
        builder.create_root(&[]);
        let mode = builder.reset_insertion_mode();
        builder.mode = mode;
        builder
    }

    pub fn tokenizer_state_for_context_elem(
        &self,
        context_element_allows_scripting: bool,
    ) -> State {
        let Some(context) = self.context_elem else {
            return State::Data;
        };
        let Some(element) = self.document.element(context) else {
            return State::Data;
        };
        if element.namespace != Namespace::Html {
            return State::Data;
        }
        let name = self.document.resolve(element.name).to_owned();
        match name.as_str() {
            "title" | "textarea" => State::RawData(RawKind::Rcdata),
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => State::RawData(RawKind::Rawtext),
            "script" => State::RawData(RawKind::ScriptData),
            "noscript" => {
                if context_element_allows_scripting {
                    State::RawData(RawKind::Rawtext)
                } else {
                    State::Data
                }
            }
            "plaintext" => State::Plaintext,
            _ => State::Data,
        }
    }

    pub fn is_fragment(&self) -> bool {
        self.context_elem.is_some()
    }

    pub fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        if self.open_elems.is_empty() {
            return false;
        }
        let node = self.adjusted_current_node();
        self.document
            .element(node)
            .is_some_and(|element| element.namespace != Namespace::Html)
    }

    fn stack_limit(&self) -> usize {
        self.open_elems.len().min(NESTING_LIMIT)
    }

    fn current_node(&self) -> NodeId {
        let limit = self.stack_limit();
        self.open_elems[limit - 1]
    }

    pub fn adjusted_current_node(&self) -> NodeId {
        if self.open_elems.len() == 1 {
            if let Some(context) = self.context_elem {
                return context;
            }
        }
        self.current_node()
    }

    fn html_elem(&self) -> NodeId {
        self.open_elems[0]
    }

    fn body_elem(&self) -> Option<NodeId> {
        if self.open_elems.len() <= 1 {
            return None;
        }
        let node = self.open_elems[1];
        if self.html_elem_named(node, "body") {
            Some(node)
        } else {
            None
        }
    }

    fn elem_name(&self, node: NodeId) -> Option<(Namespace, &str)> {
        self.document
            .element(node)
            .map(|element| (element.namespace, self.document.resolve(element.name)))
    }

    fn html_elem_named(&self, node: NodeId, name: &str) -> bool {
        self.elem_name(node)
            .is_some_and(|(namespace, local)| namespace == Namespace::Html && local == name)
    }

    fn is_parsing_template_contents(&self) -> bool {
        self.in_html_elem_named("template")
            || self
                .context_elem
                .is_some_and(|context| self.html_elem_named(context, "template"))
    }

    fn in_html_elem_named(&self, name: &str) -> bool {
        self.open_elems
            .iter()
            .any(|&node| self.html_elem_named(node, name))
    }

    fn current_node_named(&self, name: &str) -> bool {
        self.html_elem_named(self.current_node(), name)
    }

    fn current_node_in<F: Fn(Namespace, &str) -> bool>(&self, set: F) -> bool {
        self.elem_in(self.current_node(), set)
    }

    fn elem_in<F: Fn(Namespace, &str) -> bool>(&self, node: NodeId, set: F) -> bool {
        self.elem_name(node)
            .is_some_and(|(namespace, local)| set(namespace, local))
    }

    fn in_scope<F: Fn(NodeId) -> bool>(&self, scope: fn(Namespace, &str) -> bool, pred: F) -> bool {
        let limit = self.stack_limit();
        for index in (0..limit).rev() {
            let node = self.open_elems[index];
            if pred(node) {
                return true;
            }
            if self
                .elem_name(node)
                .is_some_and(|(namespace, local)| scope(namespace, local))
            {
                return false;
            }
        }
        false
    }

    fn in_scope_named(&self, scope: fn(Namespace, &str) -> bool, name: &str) -> bool {
        let limit = self.stack_limit();
        for index in (0..limit).rev() {
            let node = self.open_elems[index];
            if self.html_elem_named(node, name) {
                return true;
            }
            if self
                .elem_name(node)
                .is_some_and(|(namespace, local)| scope(namespace, local))
            {
                return false;
            }
        }
        false
    }

    fn push(&mut self, elem: NodeId) {
        self.open_elems.push(elem);
    }

    fn pop(&mut self) -> NodeId {
        let elem = self.open_elems.pop().expect("no current element");
        if self.document.is_html_element_named(elem, "option") {
            self.maybe_clone_an_option_into_selectedcontent(elem);
        }
        elem
    }

    fn remove_from_stack(&mut self, elem: NodeId) {
        let limit = self.stack_limit();
        if let Some(position) = self.open_elems[..limit]
            .iter()
            .rposition(|node| *node == elem)
        {
            self.open_elems.remove(position);
            if self.document.is_html_element_named(elem, "option") {
                self.maybe_clone_an_option_into_selectedcontent(elem);
            }
        }
    }

    fn generate_implied_end_tags<F: Fn(Namespace, &str) -> bool>(&mut self, set: F) {
        loop {
            let Some(&node) = self.open_elems.last() else {
                return;
            };
            let matched = self
                .elem_name(node)
                .is_some_and(|(namespace, local)| set(namespace, local));
            if !matched {
                return;
            }
            self.pop();
        }
    }

    fn generate_implied_end_except(&mut self, except: &str) {
        self.generate_implied_end_tags(|namespace, name| {
            !(namespace == Namespace::Html && name == except)
                && cursory_implied_end(namespace, name)
        });
    }

    fn pop_until_current<F: Fn(Namespace, &str) -> bool>(&mut self, set: F) {
        while !self.current_node_in(&set) {
            self.open_elems.pop();
        }
    }

    fn pop_until<F: Fn(Namespace, &str) -> bool>(&mut self, pred: F) -> usize {
        let mut count = 0;
        loop {
            count += 1;
            let Some(elem) = self.open_elems.pop() else {
                break;
            };
            let matched = self
                .elem_name(elem)
                .is_some_and(|(namespace, local)| pred(namespace, local));
            if matched {
                break;
            }
        }
        count
    }

    fn pop_until_named(&mut self, name: &str) -> usize {
        self.pop_until(|namespace, local| namespace == Namespace::Html && local == name)
    }

    fn expect_to_close(&mut self, name: &str) {
        let _ = self.pop_until_named(name);
    }

    fn close_p_element(&mut self) {
        self.generate_implied_end_tags(|namespace, name| {
            cursory_implied_end(namespace, name) && !(namespace == Namespace::Html && name == "p")
        });
        self.expect_to_close("p");
    }

    fn close_p_element_in_button_scope(&mut self) {
        if self.in_scope_named(button_scope, "p") {
            self.close_p_element();
        }
    }

    fn check_body_end(&self) {}

    fn clear_active_formatting_to_marker(&mut self) {
        while let Some(entry) = self.active_formatting.pop() {
            if matches!(entry, FormatEntry::Marker) {
                break;
            }
        }
    }

    fn position_in_active_formatting(&self, element: NodeId) -> Option<usize> {
        self.active_formatting.iter().position(|entry| match entry {
            FormatEntry::Marker => false,
            FormatEntry::Element(node, _) => *node == element,
        })
    }

    fn is_marker_or_open(&self, entry: &FormatEntry) -> bool {
        match entry {
            FormatEntry::Marker => true,
            FormatEntry::Element(node, _) => self.open_elems.iter().rev().any(|open| open == node),
        }
    }

    fn active_formatting_end_entry<F: Fn(&Tag) -> bool>(
        &self,
        pred: F,
    ) -> Option<(usize, NodeId, Tag)> {
        for (index, entry) in self.active_formatting.iter().enumerate().rev() {
            match entry {
                FormatEntry::Marker => return None,
                FormatEntry::Element(node, tag) => {
                    if pred(tag) {
                        return Some((index, *node, tag.clone()));
                    }
                }
            }
        }
        None
    }

    fn reconstruct_active_formatting_elements(&mut self) {
        let Some(last) = self.active_formatting.last() else {
            return;
        };
        if self.is_marker_or_open(last) {
            return;
        }
        let mut entry_index = self.active_formatting.len() - 1;
        loop {
            if entry_index == 0 {
                break;
            }
            entry_index -= 1;
            if self.is_marker_or_open(&self.active_formatting[entry_index]) {
                entry_index += 1;
                break;
            }
        }
        loop {
            let tag = match &self.active_formatting[entry_index] {
                FormatEntry::Element(_, tag) => tag.clone(),
                FormatEntry::Marker => panic!("found marker during reconstruction"),
            };
            let new_element =
                self.insert_element(PushFlag::Push, Namespace::Html, &tag.name, &tag.attrs);
            self.active_formatting[entry_index] = FormatEntry::Element(new_element, tag);
            if entry_index == self.active_formatting.len() - 1 {
                break;
            }
            entry_index += 1;
        }
    }

    fn create_formatting_element_for(&mut self, tag: &Tag) -> NodeId {
        let mut first_match = None;
        let mut matches = 0usize;
        for (index, entry) in self.active_formatting.iter().enumerate().rev() {
            match entry {
                FormatEntry::Marker => break,
                FormatEntry::Element(_, old_tag) => {
                    if tag.equiv_modulo_attr_order(old_tag) {
                        first_match = Some(index);
                        matches += 1;
                    }
                }
            }
        }
        if matches >= 3 {
            if let Some(index) = first_match {
                self.active_formatting.remove(index);
            }
        }
        let elem = self.insert_element(PushFlag::Push, Namespace::Html, &tag.name, &tag.attrs);
        self.active_formatting
            .push(FormatEntry::Element(elem, tag.clone()));
        elem
    }

    fn process_end_tag_in_body(&mut self, tag: &Tag) {
        let mut match_idx = None;
        for index in (0..self.open_elems.len()).rev() {
            let elem = self.open_elems[index];
            if self.html_elem_named(elem, &tag.name) {
                match_idx = Some(index);
                break;
            }
            if self.elem_in(elem, special_tag) {
                return;
            }
        }
        let Some(match_idx) = match_idx else {
            return;
        };
        self.generate_implied_end_except(&tag.name);
        let len = self.open_elems.len();
        if match_idx >= len {
            return;
        }
        self.open_elems.truncate(match_idx);
    }

    fn handle_misnested_a_tags(&mut self, _tag: &Tag) {
        let mut found = None;
        for entry in self.active_formatting.iter().rev() {
            match entry {
                FormatEntry::Marker => break,
                FormatEntry::Element(node, _) => {
                    if self.html_elem_named(*node, "a") {
                        found = Some(*node);
                        break;
                    }
                }
            }
        }
        let Some(node) = found else {
            return;
        };
        self.adoption_agency("a");
        if let Some(index) = self.position_in_active_formatting(node) {
            self.active_formatting.remove(index);
        }
        self.remove_from_stack(node);
    }

    fn adoption_agency(&mut self, subject: &str) {
        if self.current_node_named(subject)
            && self
                .position_in_active_formatting(self.current_node())
                .is_none()
        {
            self.pop();
            return;
        }
        for _ in 0..8 {
            let Some((fmt_elem_index, fmt_elem, fmt_elem_tag)) =
                self.active_formatting_end_entry(|tag| tag.name == subject)
            else {
                self.process_end_tag_in_body(&Tag::end(subject));
                return;
            };
            let stack_limit = self.stack_limit();
            let maybe_stack_index = self.open_elems[..stack_limit]
                .iter()
                .rposition(|node| *node == fmt_elem);
            let Some(fmt_elem_stack_index) = maybe_stack_index else {
                self.active_formatting.remove(fmt_elem_index);
                return;
            };
            if !self.in_scope(default_scope, |node| node == fmt_elem) {
                return;
            }
            let stack_limit = self.stack_limit();
            let maybe_furthest = self.open_elems[..stack_limit]
                .iter()
                .enumerate()
                .skip(fmt_elem_stack_index)
                .find(|(_, node)| self.elem_in(**node, special_tag))
                .map(|(index, node)| (index, *node));
            let Some((furthest_block_index, furthest_block)) = maybe_furthest else {
                self.open_elems.truncate(fmt_elem_stack_index);
                self.active_formatting.remove(fmt_elem_index);
                return;
            };
            let common_ancestor = self.open_elems[fmt_elem_stack_index - 1];
            let mut bookmark = Bookmark::Replace(fmt_elem);
            let mut node_index = furthest_block_index;
            let mut last_node = furthest_block;
            let mut inner_counter = 0;
            loop {
                inner_counter += 1;
                node_index -= 1;
                let mut node = self.open_elems[node_index];
                if node == fmt_elem {
                    break;
                }
                if inner_counter > 3 {
                    if let Some(position) = self.position_in_active_formatting(node) {
                        self.active_formatting.remove(position);
                    }
                    self.open_elems.remove(node_index);
                    continue;
                }
                let Some(node_formatting_index) = self.position_in_active_formatting(node) else {
                    self.open_elems.remove(node_index);
                    continue;
                };
                let node_tag = match &self.active_formatting[node_formatting_index] {
                    FormatEntry::Element(_, tag) => tag.clone(),
                    FormatEntry::Marker => panic!("found marker during adoption agency"),
                };
                let new_element =
                    self.create_element_node(Namespace::Html, &node_tag.name, &node_tag.attrs);
                self.open_elems[node_index] = new_element;
                self.active_formatting[node_formatting_index] =
                    FormatEntry::Element(new_element, node_tag);
                node = new_element;
                if last_node == furthest_block {
                    bookmark = Bookmark::InsertAfter(node);
                }
                self.document.detach(last_node);
                self.document.append_child(node, last_node);
                last_node = node;
            }
            self.document.detach(last_node);
            self.insert_appropriately(InsertionChild::Node(last_node), Some(common_ancestor));
            let new_element =
                self.create_element_node(Namespace::Html, &fmt_elem_tag.name, &fmt_elem_tag.attrs);
            let new_entry = FormatEntry::Element(new_element, fmt_elem_tag);
            self.reparent_children(furthest_block, new_element);
            self.document.append_child(furthest_block, new_element);
            match bookmark {
                Bookmark::Replace(to_replace) => {
                    if let Some(index) = self.position_in_active_formatting(to_replace) {
                        self.active_formatting[index] = new_entry;
                    }
                }
                Bookmark::InsertAfter(previous) => {
                    if let Some(index) = self.position_in_active_formatting(previous) {
                        self.active_formatting.insert(index + 1, new_entry);
                        if let Some(old_index) = self.position_in_active_formatting(fmt_elem) {
                            self.active_formatting.remove(old_index);
                        }
                    }
                }
            }
            self.remove_from_stack(fmt_elem);
            let new_furthest_index = self.open_elems[..self.stack_limit()]
                .iter()
                .position(|node| *node == furthest_block);
            if let Some(index) = new_furthest_index {
                self.open_elems.insert(index + 1, new_element);
            }
        }
    }

    fn reset_insertion_mode(&self) -> InsertionMode {
        let limit = self.stack_limit();
        for index in (0..limit).rev() {
            let last = index == 0;
            let mut node = if last {
                match self.context_elem {
                    Some(context) => context,
                    None => self.open_elems[index],
                }
            } else {
                self.open_elems[index]
            };
            if last && self.context_elem.is_none() {
                node = self.open_elems[index];
            }
            let Some(element) = self.document.element(node) else {
                continue;
            };
            if element.namespace != Namespace::Html {
                continue;
            }
            let name = self.document.resolve(element.name).to_owned();
            match name.as_str() {
                "td" | "th" if !last => return InsertionMode::InCell,
                "tr" => return InsertionMode::InRow,
                "tbody" | "thead" | "tfoot" => return InsertionMode::InTableBody,
                "caption" => return InsertionMode::InCaption,
                "colgroup" => return InsertionMode::InColumnGroup,
                "table" => return InsertionMode::InTable,
                "template" => {
                    if let Some(mode) = self.template_modes.last() {
                        return *mode;
                    }
                }
                "head" if !last => return InsertionMode::InHead,
                "body" => return InsertionMode::InBody,
                "frameset" => return InsertionMode::InFrameset,
                "html" => {
                    return if self.head_elem.is_none() {
                        InsertionMode::BeforeHead
                    } else {
                        InsertionMode::AfterHead
                    };
                }
                _ => {}
            }
        }
        InsertionMode::InBody
    }

    fn close_the_cell(&mut self) {
        self.generate_implied_end_tags(cursory_implied_end);
        let _ = self.pop_until(td_th);
        self.clear_active_formatting_to_marker();
    }

    fn is_type_hidden(&self, tag: &Tag) -> bool {
        tag.get_attribute("type")
            .is_some_and(|value| value.eq_ignore_ascii_case("hidden"))
    }

    fn create_element_node(
        &mut self,
        namespace: Namespace,
        name: &str,
        attrs: &[PendingAttribute],
    ) -> NodeId {
        let name_symbol = self.document.intern(name);
        let mut dom_attrs = Vec::with_capacity(attrs.len());
        for attribute in attrs {
            let symbol = self.document.intern(&attribute.name);
            dom_attrs.push(Attribute::with_namespace(
                symbol,
                attribute.namespace,
                attribute.value.clone(),
            ));
        }
        let node = self.document.create_element_with_symbol_and_attributes(
            name_symbol,
            namespace,
            dom_attrs,
        );
        if namespace == Namespace::Html && name == "template" {
            self.document.ensure_template_contents(node);
        }
        node
    }

    fn add_attrs_if_missing(&mut self, target: NodeId, attrs: &[PendingAttribute]) {
        let mut dom_attrs = Vec::with_capacity(attrs.len());
        for attribute in attrs {
            let symbol = self.document.intern(&attribute.name);
            dom_attrs.push(Attribute::with_namespace(
                symbol,
                attribute.namespace,
                attribute.value.clone(),
            ));
        }
        self.document.add_attributes_if_missing(target, &dom_attrs);
    }

    fn appropriate_place_for_insertion(
        &mut self,
        override_target: Option<NodeId>,
    ) -> InsertionPoint {
        let target = override_target.unwrap_or_else(|| self.current_node());
        if !(self.foster_parenting && self.elem_in(target, foster_target)) {
            if self.html_elem_named(target, "template") {
                let contents = self.document.ensure_template_contents(target);
                return InsertionPoint::LastChild(contents);
            }
            return InsertionPoint::LastChild(target);
        }
        let limit = self.stack_limit();
        let elems: Vec<NodeId> = self.open_elems[..limit].to_vec();
        for index in (0..elems.len()).rev() {
            let elem = elems[index];
            if self.html_elem_named(elem, "template") {
                let contents = self.document.ensure_template_contents(elem);
                return InsertionPoint::LastChild(contents);
            }
            if self.html_elem_named(elem, "table") {
                let prev_element = elems[index - 1];
                return InsertionPoint::TableFosterParenting {
                    element: elem,
                    prev_element,
                };
            }
        }
        InsertionPoint::LastChild(self.html_elem())
    }

    fn can_insert_node_into(&self, parent: NodeId, child: NodeId) -> bool {
        if parent != self.document.root() {
            return true;
        }
        match self.document.kind(child) {
            Some(NodeKind::Element(_)) => !self.document.children(parent).any(|existing| {
                existing != child
                    && matches!(self.document.kind(existing), Some(NodeKind::Element(_)))
            }),
            Some(NodeKind::Text(_)) => false,
            _ => true,
        }
    }

    fn append_child_or_text(&mut self, parent: NodeId, child: InsertionChild) {
        match child {
            InsertionChild::Node(node) => {
                if self.can_insert_node_into(parent, node) {
                    self.document.append_child(parent, node);
                }
            }
            InsertionChild::Text(text) => {
                if parent != self.document.root() {
                    self.document.append_text(parent, &text);
                }
            }
        }
    }

    fn insert_before_or_text(&mut self, parent: NodeId, sibling: NodeId, child: InsertionChild) {
        match child {
            InsertionChild::Node(node) => {
                if self.can_insert_node_into(parent, node) {
                    self.document.insert_before(parent, node, Some(sibling));
                }
            }
            InsertionChild::Text(text) => {
                if parent != self.document.root() {
                    self.document
                        .insert_text_before(parent, &text, Some(sibling));
                }
            }
        }
    }

    fn insert_at(&mut self, point: InsertionPoint, child: InsertionChild) {
        match point {
            InsertionPoint::LastChild(parent) => self.append_child_or_text(parent, child),
            InsertionPoint::TableFosterParenting {
                element,
                prev_element,
            } => {
                if let Some(parent) = self.document.parent(element) {
                    self.insert_before_or_text(parent, element, child);
                } else {
                    self.append_child_or_text(prev_element, child);
                }
            }
        }
    }

    fn insert_appropriately(&mut self, child: InsertionChild, override_target: Option<NodeId>) {
        let point = self.appropriate_place_for_insertion(override_target);
        self.insert_at(point, child);
    }

    fn insert_element(
        &mut self,
        push: PushFlag,
        namespace: Namespace,
        name: &str,
        attrs: &[PendingAttribute],
    ) -> NodeId {
        let point = self.appropriate_place_for_insertion(None);
        let elem = self.create_element_node(namespace, name, attrs);
        self.insert_at(point, InsertionChild::Node(elem));
        if matches!(push, PushFlag::Push) {
            self.push(elem);
        }
        elem
    }

    fn insert_element_for(&mut self, tag: &Tag) -> NodeId {
        self.insert_element(PushFlag::Push, Namespace::Html, &tag.name, &tag.attrs)
    }

    fn insert_and_pop_element_for(&mut self, tag: &Tag) -> NodeId {
        self.insert_element(PushFlag::NoPush, Namespace::Html, &tag.name, &tag.attrs)
    }

    fn insert_phantom(&mut self, name: &str) -> NodeId {
        self.insert_element(PushFlag::Push, Namespace::Html, name, &[])
    }

    fn append_text(&mut self, text: String) -> ProcessResult {
        self.insert_appropriately(InsertionChild::Text(text), None);
        ProcessResult::Done
    }

    fn append_comment(&mut self, text: String) -> ProcessResult {
        let comment = self.document.create_comment(&text);
        self.insert_appropriately(InsertionChild::Node(comment), None);
        ProcessResult::Done
    }

    fn append_comment_to_doc(&mut self, text: String) -> ProcessResult {
        let comment = self.document.create_comment(&text);
        let root = self.document.root();
        self.document.append_child(root, comment);
        ProcessResult::Done
    }

    fn append_comment_to_html(&mut self, text: String) -> ProcessResult {
        let html = self.html_elem();
        let comment = self.document.create_comment(&text);
        self.document.append_child(html, comment);
        ProcessResult::Done
    }

    fn append_processing_instruction(&mut self, target: String, data: String) -> ProcessResult {
        let node = self.document.create_processing_instruction(&target, &data);
        self.insert_appropriately(InsertionChild::Node(node), None);
        ProcessResult::Done
    }

    fn append_processing_instruction_to_doc(
        &mut self,
        target: String,
        data: String,
    ) -> ProcessResult {
        let node = self.document.create_processing_instruction(&target, &data);
        let root = self.document.root();
        self.document.append_child(root, node);
        ProcessResult::Done
    }

    fn append_processing_instruction_to_html(
        &mut self,
        target: String,
        data: String,
    ) -> ProcessResult {
        let html = self.html_elem();
        let node = self.document.create_processing_instruction(&target, &data);
        self.document.append_child(html, node);
        ProcessResult::Done
    }

    fn create_root(&mut self, attrs: &[PendingAttribute]) {
        let elem = self.create_element_node(Namespace::Html, "html", attrs);
        self.push(elem);
        let root = self.document.root();
        self.document.append_child(root, elem);
    }

    fn to_raw_text_mode(&mut self, kind: RawKind) -> ProcessResult {
        self.orig_mode = Some(self.mode);
        self.mode = InsertionMode::Text;
        ProcessResult::ToRawData(kind)
    }

    fn parse_raw_data(&mut self, tag: &Tag, kind: RawKind) -> ProcessResult {
        self.insert_element_for(tag);
        self.to_raw_text_mode(kind)
    }

    fn foster_parent_in_body(&mut self, token: Token) -> ProcessResult {
        self.foster_parenting = true;
        let result = self.step(InsertionMode::InBody, token);
        self.foster_parenting = false;
        result
    }

    fn process_chars_in_table(&mut self, token: Token) -> ProcessResult {
        if self.current_node_in(table_outer) {
            self.pending_table_text.clear();
            self.orig_mode = Some(self.mode);
            ProcessResult::Reprocess(InsertionMode::InTableText, token)
        } else {
            self.foster_parent_in_body(token)
        }
    }

    fn set_quirks_mode(&mut self, mode: QuirksMode) {
        self.quirks_mode = mode;
        self.document.set_quirks_mode(mode);
    }

    fn reparent_children(&mut self, node: NodeId, new_parent: NodeId) {
        let children: Vec<NodeId> = self.document.children(node).collect();
        for child in children {
            self.document.append_child(new_parent, child);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, target: NodeId) -> bool {
        self.document
            .attribute(target, "encoding")
            .is_some_and(|value| {
                value.eq_ignore_ascii_case("text/html")
                    || value.eq_ignore_ascii_case("application/xhtml+xml")
            })
    }

    fn is_foreign(&self, token: &Token) -> bool {
        if matches!(token, Token::Eof) {
            return false;
        }
        if self.open_elems.is_empty() {
            return false;
        }
        let current = self.adjusted_current_node();
        let Some((namespace, name)) = self.elem_name(current) else {
            return false;
        };
        let name = name.to_owned();
        if namespace == Namespace::Html {
            return false;
        }
        if mathml_text_integration_point(namespace, &name) {
            match token {
                Token::Characters(..) | Token::NullCharacter => return false,
                Token::Tag(tag)
                    if tag.is_start() && tag.name != "mglyph" && tag.name != "malignmark" =>
                {
                    return false;
                }
                _ => {}
            }
        }
        if svg_html_integration_point(namespace, &name) {
            match token {
                Token::Characters(..) | Token::NullCharacter => return false,
                Token::Tag(tag) if tag.is_start() => return false,
                _ => {}
            }
        }
        if namespace == Namespace::MathMl && name == "annotation-xml" {
            match token {
                Token::Tag(tag) if tag.is_start() && tag.name == "svg" => return false,
                Token::Characters(..) | Token::NullCharacter => {
                    return !self.is_mathml_annotation_xml_integration_point(current);
                }
                Token::Tag(tag) if tag.is_start() => {
                    return !self.is_mathml_annotation_xml_integration_point(current);
                }
                _ => {}
            }
        }
        true
    }

    fn adjust_attributes<F: FnMut(&str) -> Option<(Namespace, String)>>(
        &self,
        tag: &mut Tag,
        mut map: F,
    ) {
        for attribute in &mut tag.attrs {
            if let Some((namespace, new_name)) = map(&attribute.name) {
                attribute.namespace = namespace;
                attribute.name = new_name;
            }
        }
    }

    fn adjust_svg_attributes(&self, tag: &mut Tag) {
        self.adjust_attributes(tag, |name| {
            let replacement = match name {
                "attributename" => "attributeName",
                "attributetype" => "attributeType",
                "basefrequency" => "baseFrequency",
                "baseprofile" => "baseProfile",
                "calcmode" => "calcMode",
                "clippathunits" => "clipPathUnits",
                "diffuseconstant" => "diffuseConstant",
                "edgemode" => "edgeMode",
                "filterunits" => "filterUnits",
                "glyphref" => "glyphRef",
                "gradienttransform" => "gradientTransform",
                "gradientunits" => "gradientUnits",
                "kernelmatrix" => "kernelMatrix",
                "kernelunitlength" => "kernelUnitLength",
                "keypoints" => "keyPoints",
                "keysplines" => "keySplines",
                "keytimes" => "keyTimes",
                "lengthadjust" => "lengthAdjust",
                "limitingconeangle" => "limitingConeAngle",
                "markerheight" => "markerHeight",
                "markerunits" => "markerUnits",
                "markerwidth" => "markerWidth",
                "maskcontentunits" => "maskContentUnits",
                "maskunits" => "maskUnits",
                "numoctaves" => "numOctaves",
                "pathlength" => "pathLength",
                "patterncontentunits" => "patternContentUnits",
                "patterntransform" => "patternTransform",
                "patternunits" => "patternUnits",
                "pointsatx" => "pointsAtX",
                "pointsaty" => "pointsAtY",
                "pointsatz" => "pointsAtZ",
                "preservealpha" => "preserveAlpha",
                "preserveaspectratio" => "preserveAspectRatio",
                "primitiveunits" => "primitiveUnits",
                "refx" => "refX",
                "refy" => "refY",
                "repeatcount" => "repeatCount",
                "repeatdur" => "repeatDur",
                "requiredextensions" => "requiredExtensions",
                "requiredfeatures" => "requiredFeatures",
                "specularconstant" => "specularConstant",
                "specularexponent" => "specularExponent",
                "spreadmethod" => "spreadMethod",
                "startoffset" => "startOffset",
                "stddeviation" => "stdDeviation",
                "stitchtiles" => "stitchTiles",
                "surfacescale" => "surfaceScale",
                "systemlanguage" => "systemLanguage",
                "tablevalues" => "tableValues",
                "targetx" => "targetX",
                "targety" => "targetY",
                "textlength" => "textLength",
                "viewbox" => "viewBox",
                "viewtarget" => "viewTarget",
                "xchannelselector" => "xChannelSelector",
                "ychannelselector" => "yChannelSelector",
                "zoomandpan" => "zoomAndPan",
                _ => return None,
            };
            Some((Namespace::None, replacement.to_owned()))
        });
    }

    fn adjust_mathml_attributes(&self, tag: &mut Tag) {
        self.adjust_attributes(tag, |name| {
            if name == "definitionurl" {
                Some((Namespace::None, "definitionURL".to_owned()))
            } else {
                None
            }
        });
    }

    fn adjust_foreign_attributes(&self, tag: &mut Tag) {
        self.adjust_attributes(tag, |name| {
            let (namespace, local) = match name {
                "xlink:actuate" => (Namespace::XLink, "actuate"),
                "xlink:arcrole" => (Namespace::XLink, "arcrole"),
                "xlink:href" => (Namespace::XLink, "href"),
                "xlink:role" => (Namespace::XLink, "role"),
                "xlink:show" => (Namespace::XLink, "show"),
                "xlink:title" => (Namespace::XLink, "title"),
                "xlink:type" => (Namespace::XLink, "type"),
                "xml:lang" => (Namespace::Xml, "lang"),
                "xml:space" => (Namespace::Xml, "space"),
                "xmlns" => (Namespace::Xmlns, "xmlns"),
                "xmlns:xlink" => (Namespace::Xmlns, "xlink"),
                _ => return None,
            };
            Some((namespace, local.to_owned()))
        });
    }

    fn adjust_svg_tag_name(&self, tag: &mut Tag) {
        let replacement = match tag.name.as_str() {
            "altglyph" => "altGlyph",
            "altglyphdef" => "altGlyphDef",
            "altglyphitem" => "altGlyphItem",
            "animatecolor" => "animateColor",
            "animatemotion" => "animateMotion",
            "animatetransform" => "animateTransform",
            "clippath" => "clipPath",
            "feblend" => "feBlend",
            "fecolormatrix" => "feColorMatrix",
            "fecomponenttransfer" => "feComponentTransfer",
            "fecomposite" => "feComposite",
            "feconvolvematrix" => "feConvolveMatrix",
            "fediffuselighting" => "feDiffuseLighting",
            "fedisplacementmap" => "feDisplacementMap",
            "fedistantlight" => "feDistantLight",
            "fedropshadow" => "feDropShadow",
            "feflood" => "feFlood",
            "fefunca" => "feFuncA",
            "fefuncb" => "feFuncB",
            "fefuncg" => "feFuncG",
            "fefuncr" => "feFuncR",
            "fegaussianblur" => "feGaussianBlur",
            "feimage" => "feImage",
            "femerge" => "feMerge",
            "femergenode" => "feMergeNode",
            "femorphology" => "feMorphology",
            "feoffset" => "feOffset",
            "fepointlight" => "fePointLight",
            "fespecularlighting" => "feSpecularLighting",
            "fespotlight" => "feSpotLight",
            "fetile" => "feTile",
            "feturbulence" => "feTurbulence",
            "foreignobject" => "foreignObject",
            "glyphref" => "glyphRef",
            "lineargradient" => "linearGradient",
            "radialgradient" => "radialGradient",
            "textpath" => "textPath",
            _ => return,
        };
        tag.name = replacement.to_owned();
    }

    fn enter_foreign(&mut self, mut tag: Tag, namespace: Namespace) -> ProcessResult {
        match namespace {
            Namespace::MathMl => self.adjust_mathml_attributes(&mut tag),
            Namespace::Svg => self.adjust_svg_attributes(&mut tag),
            _ => {}
        }
        self.adjust_foreign_attributes(&mut tag);
        if tag.self_closing {
            self.insert_element(PushFlag::NoPush, namespace, &tag.name, &tag.attrs);
            ProcessResult::DoneAckSelfClosing
        } else {
            self.insert_element(PushFlag::Push, namespace, &tag.name, &tag.attrs);
            ProcessResult::Done
        }
    }

    fn foreign_start_tag(&mut self, mut tag: Tag) -> ProcessResult {
        let current = self.adjusted_current_node();
        let current_ns = self
            .document
            .element(current)
            .map(|element| element.namespace)
            .unwrap_or(Namespace::None);
        match current_ns {
            Namespace::MathMl => self.adjust_mathml_attributes(&mut tag),
            Namespace::Svg => {
                self.adjust_svg_tag_name(&mut tag);
                self.adjust_svg_attributes(&mut tag);
            }
            _ => {}
        }
        self.adjust_foreign_attributes(&mut tag);
        if tag.self_closing {
            self.insert_element(PushFlag::NoPush, current_ns, &tag.name, &tag.attrs);
            ProcessResult::DoneAckSelfClosing
        } else {
            self.insert_element(PushFlag::Push, current_ns, &tag.name, &tag.attrs);
            ProcessResult::Done
        }
    }

    fn unexpected_start_tag_in_foreign_content(&mut self, tag: Tag) -> ProcessResult {
        while !self.current_node_in(|namespace, name| {
            namespace == Namespace::Html
                || mathml_text_integration_point(namespace, name)
                || svg_html_integration_point(namespace, name)
        }) {
            self.pop();
        }
        let mode = self.mode;
        self.step(mode, Token::Tag(tag))
    }

    fn option_nearest_ancestor_select(&self, option: NodeId) -> Option<NodeId> {
        let mut saw_optgroup = false;
        let mut current = self.document.parent(option)?;
        loop {
            if let Some((namespace, name)) = self.elem_name(current) {
                if namespace == Namespace::Html {
                    if matches!(name, "datalist" | "hr" | "option") {
                        return None;
                    }
                    if name == "optgroup" {
                        if saw_optgroup {
                            return None;
                        }
                        saw_optgroup = true;
                    }
                    if name == "select" {
                        return Some(current);
                    }
                }
            }
            current = self.document.parent(current)?;
        }
    }

    fn find_selectedcontent_descendant(&self, select: NodeId) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.document.children(select).collect();
        stack.reverse();
        let mut found = None;
        while let Some(node) = stack.pop() {
            if self.html_elem_named(node, "selectedcontent") {
                found = Some(node);
                break;
            }
            let mut children: Vec<NodeId> = self.document.children(node).collect();
            children.reverse();
            stack.extend(children);
        }
        found
    }

    fn get_a_selects_enabled_selectedcontent(&self, select: NodeId) -> Option<NodeId> {
        let has_multiple = self.document.attributes(select).iter().any(|attribute| {
            attribute.namespace == Namespace::None
                && self.document.resolve(attribute.name) == "multiple"
        });
        if has_multiple {
            return None;
        }
        self.find_selectedcontent_descendant(select)
    }

    fn collect_option_descendants(&self, select: NodeId) -> Vec<NodeId> {
        let mut stack: Vec<NodeId> = self.document.children(select).collect();
        stack.reverse();
        let mut options = Vec::new();
        while let Some(node) = stack.pop() {
            if self.html_elem_named(node, "option") {
                options.push(node);
            }
            let mut children: Vec<NodeId> = self.document.children(node).collect();
            children.reverse();
            stack.extend(children);
        }
        options
    }

    fn has_selected_attribute(&self, option: NodeId) -> bool {
        self.document.attributes(option).iter().any(|attribute| {
            attribute.namespace == Namespace::None
                && self.document.resolve(attribute.name) == "selected"
        })
    }

    fn clone_node_with_subtree(&mut self, node: NodeId) -> NodeId {
        match self.document.get(node).map(|data| data.kind.clone()) {
            Some(NodeKind::Text(text)) => self.document.create_text(&text),
            Some(NodeKind::Comment(text)) => self.document.create_comment(&text),
            Some(NodeKind::ProcessingInstruction { target, data }) => {
                self.document.create_processing_instruction(&target, &data)
            }
            Some(NodeKind::DocumentType(doctype)) => self.document.create_doctype(doctype),
            Some(NodeKind::DocumentFragment) => self.document.create_document_fragment(),
            Some(NodeKind::Document) => self.document.create_document_fragment(),
            Some(NodeKind::Element(element)) => {
                let cloned = self.document.create_element_with_symbol_and_attributes(
                    element.name,
                    element.namespace,
                    element.attributes.clone(),
                );
                let is_template = element.namespace == Namespace::Html
                    && self.document.resolve(element.name) == "template";
                if element.namespace == Namespace::Html
                    && self.document.resolve(element.name) == "template"
                {
                    self.document.ensure_template_contents(cloned);
                }
                let children: Vec<NodeId> = self.document.children(node).collect();
                for child in children {
                    let cloned_child = self.clone_node_with_subtree(child);
                    self.document.append_child(cloned, cloned_child);
                }
                if is_template {
                    if let Some(original_contents) = self.document.template_contents(node) {
                        let target_contents = self.document.ensure_template_contents(cloned);
                        let contents_children: Vec<NodeId> =
                            self.document.children(original_contents).collect();
                        for child in contents_children {
                            let cloned_child = self.clone_node_with_subtree(child);
                            self.document.append_child(target_contents, cloned_child);
                        }
                    }
                }
                cloned
            }
            None => self.document.create_comment(""),
        }
    }

    fn clone_an_option_into_selectedcontent(&mut self, option: NodeId, selectedcontent: NodeId) {
        let existing: Vec<NodeId> = self.document.children(selectedcontent).collect();
        for child in existing {
            self.document.remove(child);
        }
        let option_children: Vec<NodeId> = self.document.children(option).collect();
        for child in option_children {
            let cloned = self.clone_node_with_subtree(child);
            self.document.append_child(selectedcontent, cloned);
        }
    }

    fn maybe_clone_an_option_into_selectedcontent(&mut self, option: NodeId) {
        if !self.document.is_html_element_named(option, "option") {
            return;
        }
        let Some(select) = self.option_nearest_ancestor_select(option) else {
            return;
        };
        let Some(selectedcontent) = self.get_a_selects_enabled_selectedcontent(select) else {
            return;
        };
        let selected = if self.has_selected_attribute(option) {
            true
        } else {
            let options = self.collect_option_descendants(select);
            if options
                .iter()
                .any(|&other| self.has_selected_attribute(other))
            {
                false
            } else {
                options.first().copied() == Some(option)
            }
        };
        if selected {
            self.clone_an_option_into_selectedcontent(option, selectedcontent);
        }
    }

    fn process_doctype(
        &mut self,
        name: Option<String>,
        public_id: Option<String>,
        system_id: Option<String>,
        force_quirks: bool,
    ) {
        if self.mode == InsertionMode::Initial {
            let (_, quirk) = data::doctype_quirks(
                name.as_deref(),
                public_id.as_deref(),
                system_id.as_deref(),
                force_quirks,
                self.iframe_srcdoc,
            );
            let doctype = Doctype::new(
                Some(name.unwrap_or_default()),
                public_id.unwrap_or_default(),
                system_id.unwrap_or_default(),
            );
            let node = self.document.create_doctype(doctype);
            let root = self.document.root();
            self.document.append_child(root, node);
            self.set_quirks_mode(quirk);
            self.mode = InsertionMode::BeforeHtml;
        }
    }

    pub fn process_token(&mut self, token: Token) -> SinkResult {
        let ignore_lf = mem::take(&mut self.ignore_lf);
        let token = match token {
            Token::Doctype {
                name,
                public_id,
                system_id,
                force_quirks,
            } => {
                self.process_doctype(name, public_id, system_id, force_quirks);
                return SinkResult::Continue;
            }
            Token::Tag(tag) => Token::Tag(tag),
            Token::Comment(text) => Token::Comment(text),
            Token::ProcessingInstruction(target, data) => {
                Token::ProcessingInstruction(target, data)
            }
            Token::NullCharacter => Token::NullCharacter,
            Token::Eof => Token::Eof,
            Token::Characters(status, mut text) => {
                if ignore_lf && text.starts_with('\n') {
                    text.remove(0);
                }
                if text.is_empty() {
                    return SinkResult::Continue;
                }
                Token::Characters(status, text)
            }
        };
        self.process_to_completion(token)
    }

    fn process_to_completion(&mut self, mut token: Token) -> SinkResult {
        let mut more_tokens: VecDeque<Token> = VecDeque::new();
        loop {
            let result = if self.is_foreign(&token) {
                self.step_foreign(token)
            } else {
                let mode = self.mode;
                self.step(mode, token)
            };
            match result {
                ProcessResult::Done | ProcessResult::DoneAckSelfClosing => {
                    let Some(next) = more_tokens.pop_front() else {
                        return SinkResult::Continue;
                    };
                    token = next;
                }
                ProcessResult::Reprocess(mode, next) => {
                    self.mode = mode;
                    token = next;
                }
                ProcessResult::ReprocessForeign(next) => {
                    token = next;
                }
                ProcessResult::SplitWhitespace(mut buffer) => {
                    let Some(first) = buffer.chars().next() else {
                        return SinkResult::Continue;
                    };
                    let is_whitespace = first.is_ascii_whitespace();
                    let split_index = buffer
                        .char_indices()
                        .skip(1)
                        .find(|(_, c)| c.is_ascii_whitespace() != is_whitespace)
                        .map(|(index, _)| index)
                        .unwrap_or(buffer.len());
                    let rest = buffer.split_off(split_index);
                    let status = if is_whitespace {
                        SplitStatus::Whitespace
                    } else {
                        SplitStatus::NotWhitespace
                    };
                    token = Token::Characters(status, buffer);
                    if !rest.is_empty() {
                        more_tokens.push_back(Token::Characters(SplitStatus::NotSplit, rest));
                    }
                }
                ProcessResult::Script(node) => return SinkResult::Script(node),
                ProcessResult::ToPlaintext => return SinkResult::ToPlaintext,
                ProcessResult::ToRawData(kind) => return SinkResult::ToRawData(kind),
            }
        }
    }

    pub fn finalize(&mut self) {
        while let Some(elem) = self.open_elems.pop() {
            if self.document.is_html_element_named(elem, "option") {
                self.maybe_clone_an_option_into_selectedcontent(elem);
            }
        }
    }

    pub fn finish(self) -> Document {
        self.document
    }
}

pub struct Parser {
    tokenizer: Tokenizer,
    builder: TreeBuilder,
    queue: VecDeque<Token>,
}

impl Parser {
    fn new(tokenizer: Tokenizer, builder: TreeBuilder) -> Self {
        Self {
            tokenizer,
            builder,
            queue: VecDeque::new(),
        }
    }

    fn run(&mut self) {
        loop {
            let token = match self.queue.pop_front() {
                Some(token) => token,
                None => {
                    self.tokenizer.set_allow_cdata(
                        self.builder
                            .adjusted_current_node_present_but_not_in_html_namespace(),
                    );
                    match self.tokenizer.next_token() {
                        RawToken::Character(text) => {
                            let mut segment = String::new();
                            for c in text.chars() {
                                if c == '\0' {
                                    if !segment.is_empty() {
                                        self.queue.push_back(Token::Characters(
                                            SplitStatus::NotSplit,
                                            mem::take(&mut segment),
                                        ));
                                    }
                                    self.queue.push_back(Token::NullCharacter);
                                } else {
                                    segment.push(c);
                                }
                            }
                            if !segment.is_empty() {
                                self.queue
                                    .push_back(Token::Characters(SplitStatus::NotSplit, segment));
                            }
                            continue;
                        }
                        RawToken::Doctype {
                            name,
                            public_id,
                            system_id,
                            force_quirks,
                        } => Token::Doctype {
                            name,
                            public_id,
                            system_id,
                            force_quirks,
                        },
                        RawToken::StartTag {
                            name,
                            attributes,
                            self_closing,
                        } => Token::Tag(Tag {
                            kind: TagKind::Start,
                            name,
                            self_closing,
                            attrs: attributes
                                .into_iter()
                                .map(|(name, value)| PendingAttribute::new(name, value))
                                .collect(),
                        }),
                        RawToken::EndTag { name } => Token::Tag(Tag::end(&name)),
                        RawToken::Comment(text) => Token::Comment(text),
                        RawToken::ProcessingInstruction { target, data } => {
                            Token::ProcessingInstruction(target, data)
                        }
                        RawToken::Eof => Token::Eof,
                    }
                }
            };
            let is_eof = matches!(token, Token::Eof);
            let result = self.builder.process_token(token);
            match result {
                SinkResult::ToRawData(kind) => {
                    self.tokenizer.set_state(State::RawData(kind));
                }
                SinkResult::ToPlaintext => {
                    self.tokenizer.set_state(State::Plaintext);
                }
                SinkResult::Continue => {}
                SinkResult::Script(node) => {
                    let written = {
                        let TreeBuilder {
                            document,
                            scripting_enabled,
                            script_runner,
                            ..
                        } = &mut self.builder;
                        if *scripting_enabled {
                            match script_runner.as_mut() {
                                Some(runner) => runner(document, node),
                                None => None,
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(text) = written {
                        self.tokenizer.insert_input(&text);
                    }
                }
            }
            if is_eof {
                break;
            }
        }
        self.builder.finalize();
    }
}

pub fn parse_document(input: &str, scripting_enabled: bool) -> Document {
    let builder = TreeBuilder::new_document(scripting_enabled);
    let tokenizer = Tokenizer::new(input, TokenizerOptions::default());
    let mut parser = Parser::new(tokenizer, builder);
    parser.run();
    parser.builder.finish()
}

pub fn parse_document_with_script_runner<F>(
    input: &str,
    scripting_enabled: bool,
    runner: F,
) -> Document
where
    F: FnMut(&mut Document, NodeId) -> Option<String> + 'static,
{
    let mut builder = TreeBuilder::new_document(scripting_enabled);
    builder.set_script_runner(runner);
    let tokenizer = Tokenizer::new(input, TokenizerOptions::default());
    let mut parser = Parser::new(tokenizer, builder);
    parser.run();
    parser.builder.finish()
}

pub fn parse_fragment(
    input: &str,
    context_namespace: Namespace,
    context_name: &str,
    scripting_enabled: bool,
) -> Document {
    let builder = TreeBuilder::new_fragment(context_namespace, context_name, scripting_enabled);
    let initial_state = builder.tokenizer_state_for_context_elem(scripting_enabled);
    let options = TokenizerOptions {
        initial_state,
        ..TokenizerOptions::default()
    };
    let tokenizer = Tokenizer::new(input, options);
    let mut parser = Parser::new(tokenizer, builder);
    parser.run();
    parser.builder.finish()
}

pub fn is_html_whitespace(c: char) -> bool {
    c.is_ascii_whitespace()
}
