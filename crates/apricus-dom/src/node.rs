use crate::symbol::Symbol;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct NodeId(pub u32);

pub const INDEX_BITS: u32 = 20;
pub const INDEX_MASK: u32 = (1 << INDEX_BITS) - 1;
pub const GENERATION_MASK: u16 = 0x0FFF;

impl NodeId {
    pub const fn from_parts(index: u32, generation: u16) -> Self {
        let packed =
            ((generation as u32 & GENERATION_MASK as u32) << INDEX_BITS) | (index & INDEX_MASK);
        Self(packed)
    }

    pub const fn index(self) -> usize {
        (self.0 & INDEX_MASK) as usize
    }

    pub const fn generation(self) -> u16 {
        ((self.0 >> INDEX_BITS) & GENERATION_MASK as u32) as u16
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Namespace {
    #[default]
    None,
    Html,
    Svg,
    MathMl,
    XLink,
    Xml,
    Xmlns,
}

impl Namespace {
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::None | Self::Html | Self::Svg | Self::MathMl => "",
            Self::XLink => "xlink ",
            Self::Xml => "xml ",
            Self::Xmlns => "xmlns ",
        }
    }

    pub const fn element_prefix(self) -> &'static str {
        match self {
            Self::Svg => "svg ",
            Self::MathMl => "math ",
            _ => "",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum QuirksMode {
    #[default]
    NoQuirks,
    Quirks,
    LimitedQuirks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: Symbol,
    pub namespace: Namespace,
    pub value: String,
}

impl Attribute {
    pub fn new(name: Symbol, value: String) -> Self {
        Self {
            name,
            namespace: Namespace::None,
            value,
        }
    }

    pub fn with_namespace(name: Symbol, namespace: Namespace, value: String) -> Self {
        Self {
            name,
            namespace,
            value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doctype {
    pub name: Option<String>,
    pub public_id: String,
    pub system_id: String,
}

impl Doctype {
    pub fn new(name: Option<String>, public_id: String, system_id: String) -> Self {
        Self {
            name,
            public_id,
            system_id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementData {
    pub name: Symbol,
    pub namespace: Namespace,
    pub attributes: Vec<Attribute>,
    pub template_contents: Option<NodeId>,
}

impl ElementData {
    pub fn new(name: Symbol, namespace: Namespace) -> Self {
        Self {
            name,
            namespace,
            attributes: Vec::new(),
            template_contents: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    DocumentFragment,
    Element(ElementData),
    Text(String),
    Comment(String),
    DocumentType(Doctype),
    ProcessingInstruction { target: String, data: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeData {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev_sibling: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
}

impl NodeData {
    pub fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        }
    }

    pub fn is_element(&self) -> bool {
        matches!(self.kind, NodeKind::Element(_))
    }

    pub fn is_text(&self) -> bool {
        matches!(self.kind, NodeKind::Text(_))
    }

    pub fn element(&self) -> Option<&ElementData> {
        match &self.kind {
            NodeKind::Element(data) => Some(data),
            _ => None,
        }
    }

    pub fn element_mut(&mut self) -> Option<&mut ElementData> {
        match &mut self.kind {
            NodeKind::Element(data) => Some(data),
            _ => None,
        }
    }
}
