use crate::bloom::AncestorBloomFilter;
use crate::tokenizer::{css_unescape, preprocess, Token, TokenKind, Tokenizer};
use apricus_dom::{Document, Namespace, NodeId, NodeKind, QuirksMode};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Specificity {
    pub ids: u32,
    pub classes: u32,
    pub types: u32,
}

impl Specificity {
    pub const fn new(ids: u32, classes: u32, types: u32) -> Self {
        Self { ids, classes, types }
    }

    pub fn add(self, other: Self) -> Self {
        Self {
            ids: self.ids.saturating_add(other.ids),
            classes: self.classes.saturating_add(other.classes),
            types: self.types.saturating_add(other.types),
        }
    }

    pub fn max(self, other: Self) -> Self {
        if other > self {
            other
        } else {
            self
        }
    }
}

impl fmt::Display for Specificity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{},{})", self.ids, self.classes, self.types)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectorError {
    pub message: String,
}

impl SelectorError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SelectorError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectorList {
    pub selectors: Vec<Selector>,
}

impl SelectorList {
    pub fn parse(input: &str) -> Result<Self, SelectorError> {
        Self::parse_with_options(input, false)
    }

    pub fn parse_forgiving(input: &str) -> Self {
        Self::parse_with_options(input, true).unwrap_or(Self { selectors: Vec::new() })
    }

    fn parse_with_options(input: &str, forgiving: bool) -> Result<Self, SelectorError> {
        Self::parse_with_options_depth(input, forgiving, 0)
    }

    fn parse_with_options_depth(
        input: &str,
        forgiving: bool,
        depth: usize,
    ) -> Result<Self, SelectorError> {
        if depth > 64 {
            return Err(SelectorError::new("selector nesting too deep"));
        }
        let parts = split_top_level_commas(input);
        if parts.is_empty() {
            return Err(SelectorError::new("empty selector list"));
        }
        let mut selectors = Vec::new();
        for part in parts {
            if part.trim().is_empty() {
                if forgiving {
                    continue;
                }
                return Err(SelectorError::new("empty selector"));
            }
            match SelectorParser::parse_complex_with_depth(&part, depth) {
                Ok(selector) => selectors.push(selector),
                Err(error) => {
                    if !forgiving {
                        return Err(error);
                    }
                }
            }
        }
        if !forgiving && selectors.is_empty() {
            return Err(SelectorError::new("empty selector list"));
        }
        Ok(Self { selectors })
    }

    pub fn specificity(&self) -> Specificity {
        self.selectors
            .iter()
            .map(Selector::specificity)
            .max()
            .unwrap_or_default()
    }

    pub fn matches(&self, document: &Document, element: NodeId) -> bool {
        let context = MatchContext::new(document);
        self.matches_with_context(&context, element)
    }

    pub fn matches_with_context(&self, context: &MatchContext<'_>, element: NodeId) -> bool {
        self.selectors
            .iter()
            .any(|selector| selector.matches_with_context(context, element))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selector {
    pub compounds: Vec<CompoundSelector>,
    pub combinators: Vec<Combinator>,
}

impl Selector {
    pub fn parse(input: &str) -> Result<Self, SelectorError> {
        SelectorParser::parse_complex_with_depth(input, 0)
    }

    pub fn specificity(&self) -> Specificity {
        let mut specificity = Specificity::default();
        for compound in &self.compounds {
            specificity = specificity.add(compound.specificity());
        }
        specificity
    }

    pub fn matches(&self, document: &Document, element: NodeId) -> bool {
        let context = MatchContext::new(document);
        self.matches_with_context(&context, element)
    }

    pub fn matches_with_context(&self, context: &MatchContext<'_>, element: NodeId) -> bool {
        if self.compounds.is_empty() {
            return false;
        }
        self.matches_at(context, element, self.compounds.len() - 1, false)
    }

    fn matches_at(
        &self,
        context: &MatchContext<'_>,
        element: NodeId,
        index: usize,
        in_functional: bool,
    ) -> bool {
        if !compound_matches(context, element, &self.compounds[index], in_functional) {
            return false;
        }
        if index == 0 {
            return true;
        }
        let combinator = self.combinators[index - 1];
        match combinator {
            Combinator::Child => {
                let Some(parent) = parent_element(context.document, element) else {
                    return false;
                };
                if !bloom_might_contain_compound(context, &self.compounds[index - 1]) {
                    return false;
                }
                self.matches_at(context, parent, index - 1, in_functional)
            }
            Combinator::Descendant => {
                if !bloom_might_contain_compound(context, &self.compounds[index - 1]) {
                    return false;
                }
                let mut current = parent_element(context.document, element);
                while let Some(ancestor) = current {
                    if compound_matches(
                        context,
                        ancestor,
                        &self.compounds[index - 1],
                        in_functional,
                    ) && self.matches_at(context, ancestor, index - 1, in_functional)
                    {
                        return true;
                    }
                    current = parent_element(context.document, ancestor);
                }
                false
            }
            Combinator::NextSibling => {
                let Some(previous) = previous_element_sibling(context.document, element) else {
                    return false;
                };
                self.matches_at(context, previous, index - 1, in_functional)
            }
            Combinator::SubsequentSibling => {
                let mut current = previous_element_sibling(context.document, element);
                while let Some(sibling) = current {
                    if self.matches_at(context, sibling, index - 1, in_functional) {
                        return true;
                    }
                    current = previous_element_sibling(context.document, sibling);
                }
                false
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    SubsequentSibling,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompoundSelector {
    pub type_selector: Option<TypeSelector>,
    pub simples: Vec<SimpleSelector>,
}

impl CompoundSelector {
    pub fn specificity(&self) -> Specificity {
        let mut specificity = Specificity::default();
        if let Some(type_selector) = &self.type_selector {
            if type_selector.name.is_some() {
                specificity.types = specificity.types.saturating_add(1);
            }
        }
        for simple in &self.simples {
            specificity = specificity.add(simple.specificity());
        }
        specificity
    }

    fn is_empty(&self) -> bool {
        self.type_selector.is_none() && self.simples.is_empty()
    }

    fn has_type_selector(&self) -> bool {
        self.type_selector.is_some()
    }

    fn has_attribute_id_or_class(&self) -> bool {
        self.simples.iter().any(|simple| {
            matches!(
                simple,
                SimpleSelector::Attribute(_) | SimpleSelector::Id(_) | SimpleSelector::Class(_)
            )
        })
    }

    fn is_quirky_active_hover_only(&self) -> bool {
        !self.has_type_selector()
            && !self.has_attribute_id_or_class()
            && !self.simples.is_empty()
            && self.simples.iter().all(|simple| {
                matches!(
                    simple,
                    SimpleSelector::PseudoClass(PseudoClass::Active)
                        | SimpleSelector::PseudoClass(PseudoClass::Hover)
                )
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeSelector {
    pub namespace: NamespaceConstraint,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NamespaceConstraint {
    Any,
    None,
    Named(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimpleSelector {
    Id(String),
    Class(String),
    Attribute(AttributeSelector),
    PseudoClass(PseudoClass),
    PseudoElement(PseudoElement),
}

impl SimpleSelector {
    pub fn specificity(&self) -> Specificity {
        match self {
            Self::Id(_) => Specificity::new(1, 0, 0),
            Self::Class(_) | Self::Attribute(_) => Specificity::new(0, 1, 0),
            Self::PseudoElement(_) => Specificity::new(0, 0, 1),
            Self::PseudoClass(pseudo) => pseudo.specificity(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeSelector {
    pub namespace: NamespaceConstraint,
    pub name: String,
    pub operator: Option<AttributeOperator>,
    pub value: Option<String>,
    pub case_sensitivity: AttributeCase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeOperator {
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeCase {
    Default,
    Sensitive,
    Insensitive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PseudoElement {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PseudoClass {
    Root,
    Empty,
    Scope,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(AnPlusB, Option<SelectorList>),
    NthLastChild(AnPlusB, Option<SelectorList>),
    NthOfType(AnPlusB),
    NthLastOfType(AnPlusB),
    Not(SelectorList),
    Is(SelectorList),
    Where(SelectorList),
    Has(Vec<RelativeSelector>),
    Lang(Vec<String>),
    Dir(String),
    Link,
    AnyLink,
    Visited,
    Hover,
    Active,
    Focus,
    FocusWithin,
    FocusVisible,
    Enabled,
    Disabled,
    Checked,
    Indeterminate,
    Required,
    Optional,
    ReadOnly,
    ReadWrite,
    PlaceholderShown,
    Default,
    Valid,
    Invalid,
    InRange,
    OutOfRange,
    Target,
    Defined,
    Open,
    Modal,
    PopoverOpen,
    Unknown(String),
}

impl PseudoClass {
    pub fn specificity(&self) -> Specificity {
        match self {
            Self::Where(_) => Specificity::new(0, 0, 0),
            Self::Is(list) | Self::Not(list) => list.specificity(),
            Self::Has(selectors) => selectors
                .iter()
                .map(|relative| relative.selector.specificity())
                .max()
                .unwrap_or_default(),
            Self::NthChild(_, Some(list)) | Self::NthLastChild(_, Some(list)) => {
                Specificity::new(0, 1, 0).add(list.specificity())
            }
            _ => Specificity::new(0, 1, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnPlusB {
    pub a: i32,
    pub b: i32,
}

impl AnPlusB {
    pub fn new(a: i32, b: i32) -> Self {
        Self { a, b }
    }

    pub fn matches(&self, index: i32) -> bool {
        if self.a == 0 {
            return index == self.b;
        }
        let difference = index - self.b;
        if difference % self.a != 0 {
            return false;
        }
        difference / self.a >= 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelativeSelector {
    pub combinator: Combinator,
    pub selector: Selector,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementState {
    pub hover: bool,
    pub active: bool,
    pub focus: bool,
    pub focus_within: bool,
    pub focus_visible: bool,
    pub visited: bool,
    pub target: bool,
    pub checked: bool,
    pub open: bool,
}

pub struct MatchContext<'a> {
    pub document: &'a Document,
    pub quirks_mode: QuirksMode,
    pub scope: Option<NodeId>,
    pub state: ElementState,
    pub ancestor_filter: Option<&'a AncestorBloomFilter>,
}

impl<'a> MatchContext<'a> {
    pub fn new(document: &'a Document) -> Self {
        Self {
            document,
            quirks_mode: document.quirks_mode,
            scope: None,
            state: ElementState::default(),
            ancestor_filter: None,
        }
    }

    pub fn with_scope(document: &'a Document, scope: NodeId) -> Self {
        let mut context = Self::new(document);
        context.scope = Some(scope);
        context
    }

    pub fn with_ancestor_filter(mut self, filter: &'a AncestorBloomFilter) -> Self {
        self.ancestor_filter = Some(filter);
        self
    }

    pub fn with_quirks_mode(mut self, quirks_mode: QuirksMode) -> Self {
        self.quirks_mode = quirks_mode;
        self
    }

    pub fn with_state(mut self, state: ElementState) -> Self {
        self.state = state;
        self
    }
}

struct SelectorParser {
    source: String,
    tokens: Vec<Token>,
    pos: usize,
}

impl SelectorParser {

    fn current(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_kind(&self, offset: usize) -> Option<&TokenKind> {
        self.tokens.get(self.pos + offset).map(|token| &token.kind)
    }

    fn at_end(&self) -> bool {
        matches!(self.current().map(|token| &token.kind), None | Some(TokenKind::Eof))
    }

    fn skip_whitespace(&mut self) -> bool {
        let mut skipped = false;
        while matches!(self.current().map(|token| &token.kind), Some(TokenKind::Whitespace)) {
            self.pos += 1;
            skipped = true;
        }
        skipped
    }

    fn parse_complex_selector(&mut self, depth: usize) -> Result<Selector, SelectorError> {
        if depth > 64 {
            return Err(SelectorError::new("selector nesting too deep"));
        }
        self.skip_whitespace();
        if self.at_end() {
            return Err(SelectorError::new("missing selector"));
        }
        let mut compounds = vec![self.parse_compound_selector(depth)?];
        let mut combinators = Vec::new();
        loop {
            let had_whitespace = self.skip_whitespace();
            if self.at_end() {
                break;
            }
            if matches!(self.current().map(|token| &token.kind), Some(TokenKind::Comma)) {
                break;
            }
            let explicit = match self.current().map(|token| &token.kind) {
                Some(TokenKind::Delim('>')) => Some(Combinator::Child),
                Some(TokenKind::Delim('+')) => Some(Combinator::NextSibling),
                Some(TokenKind::Delim('~')) => Some(Combinator::SubsequentSibling),
                _ => None,
            };
            let combinator = if let Some(combinator) = explicit {
                self.pos += 1;
                self.skip_whitespace();
                combinator
            } else if had_whitespace {
                Combinator::Descendant
            } else {
                return Err(SelectorError::new("expected combinators between compound selectors"));
            };
            if self.at_end() {
                return Err(SelectorError::new("trailing combinator"));
            }
            combinators.push(combinator);
            compounds.push(self.parse_compound_selector(depth)?);
        }
        if combinators.len() + 1 != compounds.len() {
            return Err(SelectorError::new("invalid selector structure"));
        }
        Ok(Selector {
            compounds,
            combinators,
        })
    }

    fn parse_compound_selector(&mut self, depth: usize) -> Result<CompoundSelector, SelectorError> {
        let type_selector = self.parse_type_selector()?;
        let mut simples = Vec::new();
        loop {
            let Some(token) = self.current() else {
                break;
            };
            match &token.kind {
                TokenKind::Hash { value, is_id } => {
                    if !*is_id {
                        return Err(SelectorError::new("invalid id selector"));
                    }
                    let value = value.clone();
                    self.pos += 1;
                    simples.push(SimpleSelector::Id(value));
                }
                TokenKind::Delim('.') => {
                    self.pos += 1;
                    match self.current().map(|token| &token.kind) {
                        Some(TokenKind::Ident(value)) => {
                            let value = value.clone();
                            self.pos += 1;
                            simples.push(SimpleSelector::Class(value));
                        }
                        _ => return Err(SelectorError::new("expected class name")),
                    }
                }
                TokenKind::LeftSquare => {
                    let attribute = self.parse_attribute_selector()?;
                    simples.push(SimpleSelector::Attribute(attribute));
                }
                TokenKind::Colon => {
                    let simple = self.parse_pseudo(depth)?;
                    simples.push(simple);
                }
                _ => break,
            }
        }
        let compound = CompoundSelector {
            type_selector,
            simples,
        };
        if compound.is_empty() {
            return Err(SelectorError::new("empty compound selector"));
        }
        Ok(compound)
    }

    fn parse_type_selector(&mut self) -> Result<Option<TypeSelector>, SelectorError> {
        match self.current().map(|token| &token.kind) {
            Some(TokenKind::Ident(name)) => {
                let name = name.clone();
                if matches!(self.peek_kind(1), Some(TokenKind::Delim('|')))
                    && matches!(self.peek_kind(2), Some(TokenKind::Ident(_) | TokenKind::Delim('*')))
                {
                    self.pos += 2;
                    let local = match self.current().map(|token| &token.kind) {
                        Some(TokenKind::Ident(local)) => Some(local.clone()),
                        Some(TokenKind::Delim('*')) => None,
                        _ => return Err(SelectorError::new("invalid namespaced type selector")),
                    };
                    self.pos += 1;
                    return Ok(Some(TypeSelector {
                        namespace: NamespaceConstraint::Named(name),
                        name: local,
                    }));
                }
                self.pos += 1;
                Ok(Some(TypeSelector {
                    namespace: NamespaceConstraint::Any,
                    name: Some(name),
                }))
            }
            Some(TokenKind::Delim('*')) => {
                if matches!(self.peek_kind(1), Some(TokenKind::Delim('|')))
                    && matches!(self.peek_kind(2), Some(TokenKind::Ident(_) | TokenKind::Delim('*')))
                {
                    self.pos += 2;
                    let local = match self.current().map(|token| &token.kind) {
                        Some(TokenKind::Ident(local)) => Some(local.clone()),
                        Some(TokenKind::Delim('*')) => None,
                        _ => return Err(SelectorError::new("invalid namespaced universal selector")),
                    };
                    self.pos += 1;
                    return Ok(Some(TypeSelector {
                        namespace: NamespaceConstraint::Any,
                        name: local,
                    }));
                }
                self.pos += 1;
                Ok(Some(TypeSelector {
                    namespace: NamespaceConstraint::Any,
                    name: None,
                }))
            }
            Some(TokenKind::Delim('|')) => {
                if !matches!(self.peek_kind(1), Some(TokenKind::Ident(_) | TokenKind::Delim('*'))) {
                    return Err(SelectorError::new("invalid type selector"));
                }
                self.pos += 1;
                let local = match self.current().map(|token| &token.kind) {
                    Some(TokenKind::Ident(local)) => Some(local.clone()),
                    Some(TokenKind::Delim('*')) => None,
                    _ => return Err(SelectorError::new("invalid type selector")),
                };
                self.pos += 1;
                Ok(Some(TypeSelector {
                    namespace: NamespaceConstraint::None,
                    name: local,
                }))
            }
            _ => Ok(None),
        }
    }

    fn parse_attribute_selector(&mut self) -> Result<AttributeSelector, SelectorError> {
        self.pos += 1;
        self.skip_whitespace();
        let (namespace, name) = match self.current().map(|token| &token.kind) {
            Some(TokenKind::Delim('|')) => {
                self.pos += 1;
                let name = match self.current().map(|token| &token.kind) {
                    Some(TokenKind::Ident(name)) => name.clone(),
                    _ => return Err(SelectorError::new("missing attribute name")),
                };
                self.pos += 1;
                (NamespaceConstraint::None, name)
            }
            Some(TokenKind::Delim('*')) => {
                if matches!(self.peek_kind(1), Some(TokenKind::Delim('|'))) {
                    self.pos += 2;
                    let name = match self.current().map(|token| &token.kind) {
                        Some(TokenKind::Ident(name)) => name.clone(),
                        _ => return Err(SelectorError::new("missing attribute name")),
                    };
                    self.pos += 1;
                    (NamespaceConstraint::Any, name)
                } else {
                    return Err(SelectorError::new("unexpected token in attribute selector"));
                }
            }
            Some(TokenKind::Ident(first)) => {
                let first = first.clone();
                if matches!(self.peek_kind(1), Some(TokenKind::Delim('|')))
                    && matches!(self.peek_kind(2), Some(TokenKind::Ident(_)))
                {
                    self.pos += 2;
                    let name = match self.current().map(|token| &token.kind) {
                        Some(TokenKind::Ident(name)) => name.clone(),
                        _ => return Err(SelectorError::new("missing attribute name")),
                    };
                    self.pos += 1;
                    (NamespaceConstraint::Named(first), name)
                } else {
                    self.pos += 1;
                    (NamespaceConstraint::Any, first)
                }
            }
            _ => return Err(SelectorError::new("missing attribute name")),
        };
        self.skip_whitespace();
        if matches!(self.current().map(|token| &token.kind), Some(TokenKind::RightSquare)) {
            self.pos += 1;
            return Ok(AttributeSelector {
                namespace,
                name,
                operator: None,
                value: None,
                case_sensitivity: AttributeCase::Default,
            });
        }
        let operator = match self.current().map(|token| &token.kind) {
            Some(TokenKind::Delim('=')) => {
                self.pos += 1;
                AttributeOperator::Equals
            }
            Some(TokenKind::Delim('~')) if matches!(self.peek_kind(1), Some(TokenKind::Delim('='))) => {
                self.pos += 2;
                AttributeOperator::Includes
            }
            Some(TokenKind::Delim('|')) if matches!(self.peek_kind(1), Some(TokenKind::Delim('='))) => {
                self.pos += 2;
                AttributeOperator::DashMatch
            }
            Some(TokenKind::Delim('^')) if matches!(self.peek_kind(1), Some(TokenKind::Delim('='))) => {
                self.pos += 2;
                AttributeOperator::Prefix
            }
            Some(TokenKind::Delim('$')) if matches!(self.peek_kind(1), Some(TokenKind::Delim('='))) => {
                self.pos += 2;
                AttributeOperator::Suffix
            }
            Some(TokenKind::Delim('*')) if matches!(self.peek_kind(1), Some(TokenKind::Delim('='))) => {
                self.pos += 2;
                AttributeOperator::Substring
            }
            _ => return Err(SelectorError::new("invalid attribute operator")),
        };
        self.skip_whitespace();
        let value = match self.current().map(|token| &token.kind) {
            Some(TokenKind::Ident(value)) | Some(TokenKind::String(value)) => {
                let value = value.clone();
                self.pos += 1;
                value
            }
            _ => return Err(SelectorError::new("missing attribute value")),
        };
        self.skip_whitespace();
        let mut case_sensitivity = AttributeCase::Default;
        if let Some(TokenKind::Ident(flag)) = self.current().map(|token| &token.kind) {
            if flag.eq_ignore_ascii_case("i") {
                case_sensitivity = AttributeCase::Insensitive;
                self.pos += 1;
                self.skip_whitespace();
            } else if flag.eq_ignore_ascii_case("s") {
                case_sensitivity = AttributeCase::Sensitive;
                self.pos += 1;
                self.skip_whitespace();
            }
        }
        if !matches!(self.current().map(|token| &token.kind), Some(TokenKind::RightSquare)) {
            return Err(SelectorError::new("unterminated attribute selector"));
        }
        self.pos += 1;
        Ok(AttributeSelector {
            namespace,
            name,
            operator: Some(operator),
            value: Some(value),
            case_sensitivity,
        })
    }

    fn parse_pseudo(&mut self, depth: usize) -> Result<SimpleSelector, SelectorError> {
        self.pos += 1;
        if matches!(self.current().map(|token| &token.kind), Some(TokenKind::Colon)) {
            self.pos += 1;
            let name = match self.current().map(|token| &token.kind) {
                Some(TokenKind::Ident(name)) => {
                    let name = name.to_ascii_lowercase();
                    self.pos += 1;
                    name
                }
                Some(TokenKind::Function(name)) => {
                    let name = name.to_ascii_lowercase();
                    let _ = self.consume_function_argument()?;
                    name
                }
                _ => return Err(SelectorError::new("expected pseudo-element name")),
            };
            return Ok(SimpleSelector::PseudoElement(PseudoElement { name }));
        }
        let token = self
            .current()
            .ok_or_else(|| SelectorError::new("missing pseudo-class"))?;
        match token.kind.clone() {
            TokenKind::Ident(name) => {
                self.pos += 1;
                let lower = name.to_ascii_lowercase();
                if matches!(lower.as_str(), "before" | "after" | "first-line" | "first-letter") {
                    return Ok(SimpleSelector::PseudoElement(PseudoElement { name: lower }));
                }
                Ok(SimpleSelector::PseudoClass(simple_pseudo_class(&lower)?))
            }
            TokenKind::Function(name) => {
                let name = name.to_ascii_lowercase();
                let argument = self.consume_function_argument()?;
                let pseudo = functional_pseudo_class(&name, &argument, depth)?;
                Ok(SimpleSelector::PseudoClass(pseudo))
            }
            _ => Err(SelectorError::new("invalid pseudo-class")),
        }
    }

    fn consume_function_argument(&mut self) -> Result<String, SelectorError> {
        let token = self
            .current()
            .ok_or_else(|| SelectorError::new("missing function token"))?;
        let TokenKind::Function(_) = token.kind else {
            return Err(SelectorError::new("expected function token"));
        };
        let argument_start = token.end;
        self.pos += 1;
        let mut depth = 1usize;
        while let Some(token) = self.current() {
            match token.kind {
                TokenKind::Function(_) | TokenKind::LeftParen => depth += 1,
                TokenKind::RightParen => {
                    depth -= 1;
                    if depth == 0 {
                        let argument = self.source[argument_start..token.start].to_owned();
                        self.pos += 1;
                        return Ok(argument);
                    }
                }
                TokenKind::Eof => break,
                _ => {}
            }
            self.pos += 1;
        }
        Err(SelectorError::new("unterminated pseudo-class function"))
    }
}

fn simple_pseudo_class(name: &str) -> Result<PseudoClass, SelectorError> {
    let pseudo = match name {
        "root" => PseudoClass::Root,
        "empty" => PseudoClass::Empty,
        "scope" => PseudoClass::Scope,
        "first-child" => PseudoClass::FirstChild,
        "last-child" => PseudoClass::LastChild,
        "only-child" => PseudoClass::OnlyChild,
        "first-of-type" => PseudoClass::FirstOfType,
        "last-of-type" => PseudoClass::LastOfType,
        "only-of-type" => PseudoClass::OnlyOfType,
        "link" => PseudoClass::Link,
        "any-link" => PseudoClass::AnyLink,
        "visited" => PseudoClass::Visited,
        "hover" => PseudoClass::Hover,
        "active" => PseudoClass::Active,
        "focus" => PseudoClass::Focus,
        "focus-within" => PseudoClass::FocusWithin,
        "focus-visible" => PseudoClass::FocusVisible,
        "enabled" => PseudoClass::Enabled,
        "disabled" => PseudoClass::Disabled,
        "checked" => PseudoClass::Checked,
        "indeterminate" => PseudoClass::Indeterminate,
        "required" => PseudoClass::Required,
        "optional" => PseudoClass::Optional,
        "read-only" => PseudoClass::ReadOnly,
        "read-write" => PseudoClass::ReadWrite,
        "placeholder-shown" => PseudoClass::PlaceholderShown,
        "default" => PseudoClass::Default,
        "valid" => PseudoClass::Valid,
        "invalid" => PseudoClass::Invalid,
        "in-range" => PseudoClass::InRange,
        "out-of-range" => PseudoClass::OutOfRange,
        "target" => PseudoClass::Target,
        "defined" => PseudoClass::Defined,
        "open" => PseudoClass::Open,
        "modal" => PseudoClass::Modal,
        "popover-open" => PseudoClass::PopoverOpen,
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" | "not" | "is"
        | "where" | "has" | "lang" | "dir" => {
            return Err(SelectorError::new("functional pseudo-class requires arguments"));
        }
        other => PseudoClass::Unknown(other.to_owned()),
    };
    Ok(pseudo)
}

fn functional_pseudo_class(
    name: &str,
    argument: &str,
    depth: usize,
) -> Result<PseudoClass, SelectorError> {
    if depth > 32 {
        return Err(SelectorError::new("functional pseudo-class nesting too deep"));
    }
    match name {
        "not" => {
            let list = SelectorList::parse_with_options_depth(argument, false, depth + 1)?;
            Ok(PseudoClass::Not(list))
        }
        "is" => {
            let list =
                SelectorList::parse_with_options_depth(argument, true, depth + 1).unwrap_or_else(
                    |_| SelectorList {
                        selectors: Vec::new(),
                    },
                );
            Ok(PseudoClass::Is(list))
        }
        "where" => {
            let list =
                SelectorList::parse_with_options_depth(argument, true, depth + 1).unwrap_or_else(
                    |_| SelectorList {
                        selectors: Vec::new(),
                    },
                );
            Ok(PseudoClass::Where(list))
        }
        "has" => {
            let list = parse_relative_selector_list(argument, depth + 1);
            Ok(PseudoClass::Has(list))
        }
        "nth-child" | "nth-last-child" => {
            let (anb, of_selector) = parse_nth_argument(argument, depth + 1)?;
            if name == "nth-child" {
                Ok(PseudoClass::NthChild(anb, of_selector))
            } else {
                Ok(PseudoClass::NthLastChild(anb, of_selector))
            }
        }
        "nth-of-type" | "nth-last-of-type" => {
            if find_nth_of(argument).is_some() {
                return Err(SelectorError::new("of clause is not allowed"));
            }
            let anb = parse_an_plus_b(argument.trim())?;
            if name == "nth-of-type" {
                Ok(PseudoClass::NthOfType(anb))
            } else {
                Ok(PseudoClass::NthLastOfType(anb))
            }
        }
        "lang" => {
            let values = parse_lang_argument(argument)?;
            Ok(PseudoClass::Lang(values))
        }
        "dir" => {
            let value = argument.trim().to_ascii_lowercase();
            if value.is_empty() {
                return Err(SelectorError::new("empty dir argument"));
            }
            Ok(PseudoClass::Dir(value))
        }
        other => Ok(PseudoClass::Unknown(other.to_owned())),
    }
}

fn parse_lang_argument(argument: &str) -> Result<Vec<String>, SelectorError> {
    let mut values = Vec::new();
    for part in split_top_level_commas(argument) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err(SelectorError::new("empty lang argument"));
        }
        let unquoted = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
        {
            &trimmed[1..trimmed.len() - 1]
        } else {
            trimmed
        };
        values.push(css_unescape(unquoted).to_ascii_lowercase());
    }
    if values.is_empty() {
        return Err(SelectorError::new("empty lang argument"));
    }
    Ok(values)
}

fn find_nth_of(argument: &str) -> Option<(String, String)> {
    let source = preprocess(argument);
    let tokens = Tokenizer::from_preprocessed(source.clone()).tokenize();
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Function(_) | TokenKind::LeftParen | TokenKind::LeftSquare => depth += 1,
            TokenKind::RightParen | TokenKind::RightSquare => depth = depth.saturating_sub(1),
            TokenKind::Ident(ref value) if depth == 0 && value.eq_ignore_ascii_case("of") => {
                let before = source[..token.start].to_owned();
                let after = source[token.end..].to_owned();
                let has_before = !before.trim().is_empty();
                let has_after = !after.trim().is_empty() || tokens[index + 1..]
                    .iter()
                    .any(|next| !matches!(next.kind, TokenKind::Whitespace | TokenKind::Eof));
                if has_before && has_after {
                    return Some((before, after));
                }
                if has_before {
                    return Some((before, after));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_nth_argument(
    argument: &str,
    depth: usize,
) -> Result<(AnPlusB, Option<SelectorList>), SelectorError> {
    if let Some((before, after)) = find_nth_of(argument) {
        let anb = parse_an_plus_b(before.trim())?;
        let list = SelectorList::parse_with_options_depth(after.trim(), false, depth)
            .map_err(|error| SelectorError::new(error.message))?;
        if list.selectors.is_empty() {
            return Err(SelectorError::new("empty of selector"));
        }
        Ok((anb, Some(list)))
    } else {
        let anb = parse_an_plus_b(argument.trim())?;
        Ok((anb, None))
    }
}

fn parse_relative_selector_list(argument: &str, depth: usize) -> Vec<RelativeSelector> {
    let mut result = Vec::new();
    for part in split_top_level_commas(argument) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut source = trimmed;
        let combinator = if let Some(rest) = source.strip_prefix('>') {
            source = rest;
            Combinator::Child
        } else if let Some(rest) = source.strip_prefix('+') {
            source = rest;
            Combinator::NextSibling
        } else if let Some(rest) = source.strip_prefix('~') {
            source = rest;
            Combinator::SubsequentSibling
        } else {
            Combinator::Descendant
        };
        match SelectorParser::parse_complex_with_depth(source.trim(), depth) {
            Ok(selector) => result.push(RelativeSelector {
                combinator,
                selector,
            }),
            Err(_) => {}
        }
    }
    result
}

impl SelectorParser {
    fn parse_complex_with_depth(input: &str, depth: usize) -> Result<Selector, SelectorError> {
        let source = preprocess(input);
        let tokens = Tokenizer::from_preprocessed(source.clone()).tokenize();
        let mut parser = Self {
            source,
            tokens,
            pos: 0,
        };
        let selector = parser.parse_complex_selector(depth)?;
        parser.skip_whitespace();
        if !parser.at_end() {
            return Err(SelectorError::new("unexpected selector tokens"));
        }
        Ok(selector)
    }
}

fn parse_an_plus_b(input: &str) -> Result<AnPlusB, SelectorError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(SelectorError::new("empty An+B"));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "odd" {
        return Ok(AnPlusB::new(2, 1));
    }
    if lower == "even" {
        return Ok(AnPlusB::new(2, 0));
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut index = 0usize;
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    let mut sign = 1i32;
    if index < chars.len() && (chars[index] == '+' || chars[index] == '-') {
        if chars[index] == '-' {
            sign = -1;
        }
        index += 1;
    }
    let digits_start = index;
    while index < chars.len() && chars[index].is_ascii_digit() {
        index += 1;
    }
    let digits: String = chars[digits_start..index].iter().collect();
    if index < chars.len() && (chars[index] == 'n' || chars[index] == 'N') {
        let coefficient = if digits.is_empty() {
            sign
        } else {
            let value: i32 = digits.parse().map_err(|_| SelectorError::new("invalid An+B"))?;
            sign.checked_mul(value).ok_or_else(|| SelectorError::new("invalid An+B"))?
        };
        index += 1;
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        let mut b = 0i32;
        if index < chars.len() {
            let mut b_sign = 1i32;
            if chars[index] == '+' || chars[index] == '-' {
                if chars[index] == '-' {
                    b_sign = -1;
                }
                index += 1;
                while index < chars.len() && chars[index].is_whitespace() {
                    index += 1;
                }
                let b_start = index;
                while index < chars.len() && chars[index].is_ascii_digit() {
                    index += 1;
                }
                if b_start == index {
                    return Err(SelectorError::new("invalid An+B offset"));
                }
                let value: i32 = chars[b_start..index]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .map_err(|_| SelectorError::new("invalid An+B offset"))?;
                b = b_sign.checked_mul(value).ok_or_else(|| SelectorError::new("invalid An+B offset"))?;
            } else {
                return Err(SelectorError::new("invalid An+B syntax"));
            }
        }
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index != chars.len() {
            return Err(SelectorError::new("invalid An+B syntax"));
        }
        return Ok(AnPlusB::new(coefficient, b));
    }
    if digits.is_empty() {
        return Err(SelectorError::new("invalid An+B"));
    }
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    if index != chars.len() {
        return Err(SelectorError::new("invalid An+B"));
    }
    let value: i32 = digits.parse().map_err(|_| SelectorError::new("invalid An+B"))?;
    Ok(AnPlusB::new(0, sign * value))
}

fn split_top_level_commas(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            current.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\\' => {
                current.push(c);
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            '"' | '\'' => {
                quote = Some(c);
                current.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    parts.push(current);
    parts
}

fn parent_node(document: &Document, element: NodeId) -> Option<NodeId> {
    document.parent(element)
}

fn parent_element(document: &Document, element: NodeId) -> Option<NodeId> {
    let parent = document.parent(element)?;
    if matches!(document.kind(parent), Some(NodeKind::Element(_))) {
        Some(parent)
    } else {
        None
    }
}

fn previous_element_sibling(document: &Document, element: NodeId) -> Option<NodeId> {
    let mut current = document.prev_sibling(element);
    while let Some(node) = current {
        if matches!(document.kind(node), Some(NodeKind::Element(_))) {
            return Some(node);
        }
        current = document.prev_sibling(node);
    }
    None
}

fn next_element_sibling(document: &Document, element: NodeId) -> Option<NodeId> {
    let mut current = document.next_sibling(element);
    while let Some(node) = current {
        if matches!(document.kind(node), Some(NodeKind::Element(_))) {
            return Some(node);
        }
        current = document.next_sibling(node);
    }
    None
}

fn element_children(document: &Document, element: NodeId) -> Vec<NodeId> {
    document
        .children(element)
        .filter(|child| matches!(document.kind(*child), Some(NodeKind::Element(_))))
        .collect()
}

fn expanded_name(document: &Document, element: NodeId) -> Option<(Namespace, String)> {
    let data = document.element(element)?;
    let name = document.resolve(data.name);
    let normalized = if data.namespace == Namespace::Html {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    };
    Some((data.namespace, normalized))
}

fn same_expanded_name(document: &Document, left: NodeId, right: NodeId) -> bool {
    expanded_name(document, left) == expanded_name(document, right)
}

fn namespace_matches(
    element_namespace: Namespace,
    constraint: &NamespaceConstraint,
) -> bool {
    match constraint {
        NamespaceConstraint::Any => true,
        NamespaceConstraint::None => element_namespace == Namespace::None,
        NamespaceConstraint::Named(name) => {
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "html" => element_namespace == Namespace::Html,
                "svg" => element_namespace == Namespace::Svg,
                "math" | "mathml" => element_namespace == Namespace::MathMl,
                other => document_namespace_prefix(other) == element_namespace,
            }
        }
    }
}

fn document_namespace_prefix(prefix: &str) -> Namespace {
    match prefix {
        "xlink" => Namespace::XLink,
        "xml" => Namespace::Xml,
        "xmlns" => Namespace::Xmlns,
        _ => Namespace::None,
    }
}

fn bloom_might_contain_compound(context: &MatchContext<'_>, compound: &CompoundSelector) -> bool {
    let Some(filter) = context.ancestor_filter else {
        return true;
    };
    if let Some(type_selector) = &compound.type_selector {
        if let Some(name) = &type_selector.name {
            if !filter.might_contain_tag(name) {
                return false;
            }
        }
    }
    for simple in &compound.simples {
        if let SimpleSelector::Class(class) = simple {
            if !filter.might_contain_class(class) {
                return false;
            }
        }
    }
    true
}

fn compound_matches(
    context: &MatchContext<'_>,
    element: NodeId,
    compound: &CompoundSelector,
    in_functional: bool,
) -> bool {
    let Some(element_data) = context.document.element(element) else {
        return false;
    };
    if context.quirks_mode == QuirksMode::Quirks
        && !in_functional
        && compound.is_quirky_active_hover_only()
        && !matches_any_link(context.document, element)
    {
        return false;
    }
    if let Some(type_selector) = &compound.type_selector {
        if !namespace_matches(element_data.namespace, &type_selector.namespace) {
            return false;
        }
        if let Some(name) = &type_selector.name {
            let local = context.document.resolve(element_data.name);
            if element_data.namespace == Namespace::Html {
                if !local.eq_ignore_ascii_case(name) {
                    return false;
                }
            } else if local != name {
                return false;
            }
        }
    }
    for simple in &compound.simples {
        let matched = match simple {
            SimpleSelector::Id(id) => id_matches(context, element, id),
            SimpleSelector::Class(class) => class_matches(context, element, class),
            SimpleSelector::Attribute(attribute) => {
                attribute_matches(context, element, attribute, element_data.namespace)
            }
            SimpleSelector::PseudoClass(pseudo) => {
                pseudo_class_matches(context, element, pseudo, in_functional)
            }
            SimpleSelector::PseudoElement(_) => false,
        };
        if !matched {
            return false;
        }
    }
    true
}

fn id_matches(context: &MatchContext<'_>, element: NodeId, selector_id: &str) -> bool {
    let Some(id) = context.document.attribute(element, "id") else {
        return false;
    };
    if context.quirks_mode == QuirksMode::Quirks {
        id.eq_ignore_ascii_case(selector_id)
    } else {
        id == selector_id
    }
}

fn class_matches(context: &MatchContext<'_>, element: NodeId, selector_class: &str) -> bool {
    let Some(classes) = context.document.attribute(element, "class") else {
        return false;
    };
    let quirks = context.quirks_mode == QuirksMode::Quirks;
    classes.split_ascii_whitespace().any(|class| {
        if quirks {
            class.eq_ignore_ascii_case(selector_class)
        } else {
            class == selector_class
        }
    })
}

fn default_html_attribute_case_insensitive(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "accept"
            | "accept-charset"
            | "align"
            | "alink"
            | "axis"
            | "bgcolor"
            | "charset"
            | "checked"
            | "clear"
            | "codetype"
            | "color"
            | "compact"
            | "declare"
            | "defer"
            | "dir"
            | "direction"
            | "disabled"
            | "enctype"
            | "face"
            | "frame"
            | "hreflang"
            | "http-equiv"
            | "lang"
            | "language"
            | "link"
            | "media"
            | "method"
            | "multiple"
            | "nohref"
            | "noresize"
            | "noshade"
            | "nowrap"
            | "readonly"
            | "rel"
            | "rev"
            | "rules"
            | "scope"
            | "scrolling"
            | "selected"
            | "shape"
            | "target"
            | "text"
            | "type"
            | "valign"
            | "valuetype"
            | "vlink"
    )
}

fn attribute_matches(
    context: &MatchContext<'_>,
    element: NodeId,
    selector: &AttributeSelector,
    element_namespace: Namespace,
) -> bool {
    let html = element_namespace == Namespace::Html;
    let wanted_namespace = match &selector.namespace {
        NamespaceConstraint::Any => None,
        NamespaceConstraint::None => Some(Namespace::None),
        NamespaceConstraint::Named(name) => Some(match name.to_ascii_lowercase().as_str() {
            "html" => Namespace::Html,
            "svg" => Namespace::Svg,
            "math" | "mathml" => Namespace::MathMl,
            "xlink" => Namespace::XLink,
            "xml" => Namespace::Xml,
            "xmlns" => Namespace::Xmlns,
            _ => return false,
        }),
    };
    let attributes = context.document.attributes(element);
    let found = attributes.iter().find(|attribute| {
        if let Some(namespace) = wanted_namespace {
            if attribute.namespace != namespace {
                return false;
            }
        } else if attribute.namespace != Namespace::None && selector.namespace != NamespaceConstraint::Any {
            return false;
        }
        let name = context.document.resolve(attribute.name);
        if html {
            name.eq_ignore_ascii_case(&selector.name)
        } else {
            name == selector.name
        }
    });
    let Some(attribute) = found else {
        return false;
    };
    let Some(operator) = selector.operator else {
        return true;
    };
    let Some(expected) = &selector.value else {
        return false;
    };
    let insensitive = match selector.case_sensitivity {
        AttributeCase::Insensitive => true,
        AttributeCase::Sensitive => false,
        AttributeCase::Default => html && default_html_attribute_case_insensitive(&selector.name),
    };
    let actual = attribute.value.as_str();
    if insensitive {
        let actual = actual.to_ascii_lowercase();
        let expected = expected.to_ascii_lowercase();
        attribute_operator_matches(operator, &actual, &expected)
    } else {
        attribute_operator_matches(operator, actual, expected)
    }
}

fn attribute_operator_matches(operator: AttributeOperator, actual: &str, expected: &str) -> bool {
    match operator {
        AttributeOperator::Equals => actual == expected,
        AttributeOperator::Includes => {
            !expected.is_empty()
                && !expected.contains(char::is_whitespace)
                && actual.split_ascii_whitespace().any(|part| part == expected)
        }
        AttributeOperator::DashMatch => {
            actual == expected
                || (actual.len() > expected.len()
                    && actual.starts_with(expected)
                    && actual.as_bytes().get(expected.len()) == Some(&b'-'))
        }
        AttributeOperator::Prefix => !expected.is_empty() && actual.starts_with(expected),
        AttributeOperator::Suffix => !expected.is_empty() && actual.ends_with(expected),
        AttributeOperator::Substring => !expected.is_empty() && actual.contains(expected),
    }
}

fn is_html_named(document: &Document, element: NodeId, name: &str) -> bool {
    document.is_html_element_named(element, name)
}

fn matches_any_link(document: &Document, element: NodeId) -> bool {
    (is_html_named(document, element, "a")
        || is_html_named(document, element, "area")
        || is_html_named(document, element, "link"))
        && document.attribute(element, "href").is_some()
}

fn is_disabled_element(document: &Document, element: NodeId) -> bool {
    let html = document.namespace(element) == Some(Namespace::Html);
    if !html {
        return false;
    }
    let Some(name) = document.local_name(element) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    if !matches!(
        name.as_str(),
        "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset"
    ) {
        return false;
    }
    if document.attribute(element, "disabled").is_some() {
        return true;
    }
    if name == "option" {
        if let Some(parent) = parent_element(document, element) {
            if is_html_named(document, parent, "optgroup") && document.attribute(parent, "disabled").is_some() {
                return true;
            }
        }
    }
    let mut current = parent_element(document, element);
    while let Some(ancestor) = current {
        if is_html_named(document, ancestor, "fieldset")
            && document.attribute(ancestor, "disabled").is_some()
        {
            return true;
        }
        current = parent_element(document, ancestor);
    }
    false
}

fn matches_lang(document: &Document, element: NodeId, wanted: &[String]) -> bool {
    let mut current = Some(element);
    let mut language: Option<String> = None;
    while let Some(node) = current {
        if let Some(value) = document
            .attribute(node, "lang")
            .or_else(|| document.attribute_ns(node, Namespace::Xml, "lang"))
        {
            if !value.is_empty() {
                language = Some(value.to_ascii_lowercase());
                break;
            }
        }
        current = document.parent(node);
    }
    let Some(language) = language else {
        return false;
    };
    for candidate in wanted {
        if candidate == "*" {
            return true;
        }
        if language == *candidate {
            return true;
        }
        if language.len() > candidate.len()
            && language.starts_with(candidate)
            && language.as_bytes().get(candidate.len()) == Some(&b'-')
        {
            return true;
        }
    }
    false
}

fn matches_dir(document: &Document, element: NodeId, wanted: &str) -> bool {
    let mut current = Some(element);
    let mut direction = None;
    while let Some(node) = current {
        if let Some(value) = document.attribute(node, "dir") {
            let lower = value.to_ascii_lowercase();
            if lower == "ltr" || lower == "rtl" {
                direction = Some(lower);
                break;
            }
        }
        current = document.parent(node);
    }
    let resolved = direction.as_deref().unwrap_or("ltr");
    wanted == resolved
}

fn nth_position_matches(
    document: &Document,
    element: NodeId,
    from_end: bool,
    anb: &AnPlusB,
    of: Option<&SelectorList>,
    context: &MatchContext<'_>,
    in_functional: bool,
) -> bool {
    let siblings: Vec<NodeId> = if let Some(parent) = parent_node(document, element) {
        document
            .children(parent)
            .filter(|child| matches!(document.kind(*child), Some(NodeKind::Element(_))))
            .collect()
    } else {
        vec![element]
    };
    let filtered: Vec<NodeId> = if let Some(list) = of {
        let filtered_context = MatchContext {
            document: context.document,
            quirks_mode: context.quirks_mode,
            scope: context.scope,
            state: context.state.clone(),
            ancestor_filter: None,
        };
        siblings
            .iter()
            .copied()
            .filter(|sibling| list.matches_with_context(&filtered_context, *sibling))
            .collect()
    } else {
        siblings
    };
    let Some(position) = filtered.iter().position(|sibling| *sibling == element) else {
        return false;
    };
    let index = if from_end {
        (filtered.len() - position) as i32
    } else {
        (position + 1) as i32
    };
    let _ = in_functional;
    anb.matches(index)
}

fn nth_of_type_matches(
    document: &Document,
    element: NodeId,
    from_end: bool,
    anb: &AnPlusB,
) -> bool {
    let siblings: Vec<NodeId> = if let Some(parent) = parent_node(document, element) {
        document
            .children(parent)
            .filter(|child| matches!(document.kind(*child), Some(NodeKind::Element(_))))
            .filter(|sibling| same_expanded_name(document, *sibling, element))
            .collect()
    } else {
        vec![element]
    };
    let Some(position) = siblings.iter().position(|sibling| *sibling == element) else {
        return false;
    };
    let index = if from_end {
        (siblings.len() - position) as i32
    } else {
        (position + 1) as i32
    };
    anb.matches(index)
}

fn relation_matches(
    context: &MatchContext<'_>,
    anchor: NodeId,
    candidate: NodeId,
    combinator: Combinator,
) -> bool {
    match combinator {
        Combinator::Descendant => {
            let mut current = parent_element(context.document, candidate);
            while let Some(ancestor) = current {
                if ancestor == anchor {
                    return true;
                }
                current = parent_element(context.document, ancestor);
            }
            false
        }
        Combinator::Child => parent_element(context.document, candidate) == Some(anchor),
        Combinator::NextSibling => previous_element_sibling(context.document, candidate) == Some(anchor),
        Combinator::SubsequentSibling => {
            let mut current = previous_element_sibling(context.document, candidate);
            while let Some(sibling) = current {
                if sibling == anchor {
                    return true;
                }
                current = previous_element_sibling(context.document, sibling);
            }
            false
        }
    }
}

fn relative_selector_matches(
    context: &MatchContext<'_>,
    anchor: NodeId,
    relative: &RelativeSelector,
) -> bool {
    let selector = &relative.selector;
    let candidates: Vec<NodeId> = match relative.combinator {
        Combinator::Descendant => context
            .document
            .descendants(anchor)
            .filter(|node| matches!(context.document.kind(*node), Some(NodeKind::Element(_))))
            .collect(),
        Combinator::Child => element_children(context.document, anchor),
        Combinator::NextSibling => next_element_sibling(context.document, anchor)
            .into_iter()
            .collect(),
        Combinator::SubsequentSibling => {
            let mut result = Vec::new();
            let mut current = next_element_sibling(context.document, anchor);
            while let Some(sibling) = current {
                result.push(sibling);
                current = next_element_sibling(context.document, sibling);
            }
            result
        }
    };
    for candidate in candidates {
        if relative_matches_at(context, anchor, relative, candidate, selector.compounds.len() - 1) {
            return true;
        }
    }
    false
}

fn relative_matches_at(
    context: &MatchContext<'_>,
    anchor: NodeId,
    relative: &RelativeSelector,
    element: NodeId,
    index: usize,
) -> bool {
    let selector = &relative.selector;
    if !compound_matches(context, element, &selector.compounds[index], true) {
        return false;
    }
    if index == 0 {
        return relation_matches(context, anchor, element, relative.combinator);
    }
    let combinator = selector.combinators[index - 1];
    match combinator {
        Combinator::Child => {
            let Some(parent) = parent_element(context.document, element) else {
                return false;
            };
            relative_matches_at(context, anchor, relative, parent, index - 1)
        }
        Combinator::Descendant => {
            let mut current = parent_element(context.document, element);
            while let Some(ancestor) = current {
                if relative_matches_at(context, anchor, relative, ancestor, index - 1) {
                    return true;
                }
                current = parent_element(context.document, ancestor);
            }
            false
        }
        Combinator::NextSibling => {
            let Some(previous) = previous_element_sibling(context.document, element) else {
                return false;
            };
            relative_matches_at(context, anchor, relative, previous, index - 1)
        }
        Combinator::SubsequentSibling => {
            let mut current = previous_element_sibling(context.document, element);
            while let Some(sibling) = current {
                if relative_matches_at(context, anchor, relative, sibling, index - 1) {
                    return true;
                }
                current = previous_element_sibling(context.document, sibling);
            }
            false
        }
    }
}

fn pseudo_class_matches(
    context: &MatchContext<'_>,
    element: NodeId,
    pseudo: &PseudoClass,
    in_functional: bool,
) -> bool {
    let document = context.document;
    match pseudo {
        PseudoClass::Root => {
            let Some(parent) = document.parent(element) else {
                return false;
            };
            matches!(document.kind(parent), Some(NodeKind::Document))
        }
        PseudoClass::Empty => document.children(element).all(|child| match document.kind(child) {
            Some(NodeKind::Comment(_)) | Some(NodeKind::ProcessingInstruction { .. }) | None => true,
            Some(NodeKind::Text(text)) => text.is_empty(),
            _ => false,
        }),
        PseudoClass::Scope => context.scope == Some(element),
        PseudoClass::FirstChild => previous_element_sibling(document, element).is_none(),
        PseudoClass::LastChild => next_element_sibling(document, element).is_none(),
        PseudoClass::OnlyChild => {
            previous_element_sibling(document, element).is_none()
                && next_element_sibling(document, element).is_none()
        }
        PseudoClass::FirstOfType => {
            let Some(parent) = parent_node(document, element) else {
                return true;
            };
            !document
                .children(parent)
                .filter(|child| matches!(document.kind(*child), Some(NodeKind::Element(_))))
                .take_while(|child| *child != element)
                .any(|sibling| same_expanded_name(document, sibling, element))
        }
        PseudoClass::LastOfType => {
            let Some(parent) = parent_node(document, element) else {
                return true;
            };
            let mut seen = false;
            for child in document.children(parent) {
                if !matches!(document.kind(child), Some(NodeKind::Element(_))) {
                    continue;
                }
                if child == element {
                    seen = true;
                    continue;
                }
                if seen && same_expanded_name(document, child, element) {
                    return false;
                }
            }
            seen
        }
        PseudoClass::OnlyOfType => {
            let Some(parent) = parent_node(document, element) else {
                return true;
            };
            let mut count = 0;
            for child in document.children(parent) {
                if matches!(document.kind(child), Some(NodeKind::Element(_)))
                    && same_expanded_name(document, child, element)
                {
                    count += 1;
                }
            }
            count <= 1
        }
        PseudoClass::NthChild(anb, of) => {
            nth_position_matches(document, element, false, anb, of.as_ref(), context, in_functional)
        }
        PseudoClass::NthLastChild(anb, of) => {
            nth_position_matches(document, element, true, anb, of.as_ref(), context, in_functional)
        }
        PseudoClass::NthOfType(anb) => nth_of_type_matches(document, element, false, anb),
        PseudoClass::NthLastOfType(anb) => nth_of_type_matches(document, element, true, anb),
        PseudoClass::Not(list) => {
            let inner_context = MatchContext {
                document: context.document,
                quirks_mode: context.quirks_mode,
                scope: context.scope,
                state: context.state.clone(),
                ancestor_filter: None,
            };
            !list
                .selectors
                .iter()
                .any(|selector| selector_matches_context(&inner_context, element, selector, true))
        }
        PseudoClass::Is(list) | PseudoClass::Where(list) => {
            let inner_context = MatchContext {
                document: context.document,
                quirks_mode: context.quirks_mode,
                scope: context.scope,
                state: context.state.clone(),
                ancestor_filter: None,
            };
            list.selectors
                .iter()
                .any(|selector| selector_matches_context(&inner_context, element, selector, true))
        }
        PseudoClass::Has(relatives) => relatives
            .iter()
            .any(|relative| relative_selector_matches(context, element, relative)),
        PseudoClass::Lang(values) => matches_lang(document, element, values),
        PseudoClass::Dir(value) => matches_dir(document, element, value),
        PseudoClass::Link | PseudoClass::AnyLink => matches_any_link(document, element),
        PseudoClass::Visited => context.state.visited,
        PseudoClass::Hover => context.state.hover,
        PseudoClass::Active => context.state.active,
        PseudoClass::Focus => context.state.focus,
        PseudoClass::FocusWithin => context.state.focus_within || context.state.focus,
        PseudoClass::FocusVisible => context.state.focus_visible,
        PseudoClass::Enabled => {
            let html = document.namespace(element) == Some(Namespace::Html);
            let name = document.local_name(element).unwrap_or("");
            html && matches!(
                name.to_ascii_lowercase().as_str(),
                "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset"
            ) && !is_disabled_element(document, element)
        }
        PseudoClass::Disabled => is_disabled_element(document, element),
        PseudoClass::Checked => {
            context.state.checked
                || (document.namespace(element) == Some(Namespace::Html)
                    && ((is_html_named(document, element, "input")
                        && matches!(
                            document.attribute(element, "type").unwrap_or("").to_ascii_lowercase().as_str(),
                            "checkbox" | "radio"
                        )
                        && document.attribute(element, "checked").is_some())
                        || (is_html_named(document, element, "option")
                            && document.attribute(element, "selected").is_some())))
        }
        PseudoClass::Indeterminate => false,
        PseudoClass::Required => {
            document.namespace(element) == Some(Namespace::Html)
                && matches!(
                    document.local_name(element).unwrap_or("").to_ascii_lowercase().as_str(),
                    "input" | "select" | "textarea"
                )
                && document.attribute(element, "required").is_some()
        }
        PseudoClass::Optional => {
            document.namespace(element) == Some(Namespace::Html)
                && matches!(
                    document.local_name(element).unwrap_or("").to_ascii_lowercase().as_str(),
                    "input" | "select" | "textarea"
                )
                && document.attribute(element, "required").is_none()
        }
        PseudoClass::ReadOnly | PseudoClass::ReadWrite => {
            let html = document.namespace(element) == Some(Namespace::Html);
            let name = document.local_name(element).unwrap_or("").to_ascii_lowercase();
            let editable = html
                && ((matches!(name.as_str(), "input" | "textarea")
                    && document.attribute(element, "readonly").is_none()
                    && document.attribute(element, "disabled").is_none())
                    || document.attribute(element, "contenteditable").is_some_and(|value| {
                        !value.eq_ignore_ascii_case("false")
                    }));
            if matches!(pseudo, PseudoClass::ReadWrite) {
                editable
            } else {
                !editable
            }
        }
        PseudoClass::PlaceholderShown => {
            if document.namespace(element) != Some(Namespace::Html) {
                return false;
            }
            let name = document.local_name(element).unwrap_or("").to_ascii_lowercase();
            if !matches!(name.as_str(), "input" | "textarea") {
                return false;
            }
            if document.attribute(element, "placeholder").is_none() {
                return false;
            }
            document.attribute(element, "value").unwrap_or("").is_empty()
        }
        PseudoClass::Default => {
            context.state.checked
                || document.attribute(element, "checked").is_some()
                || document.attribute(element, "selected").is_some()
        }
        PseudoClass::Valid | PseudoClass::Invalid | PseudoClass::InRange | PseudoClass::OutOfRange => {
            false
        }
        PseudoClass::Target => context.state.target,
        PseudoClass::Defined => true,
        PseudoClass::Open => {
            context.state.open || document.attribute(element, "open").is_some()
        }
        PseudoClass::Modal | PseudoClass::PopoverOpen => false,
        PseudoClass::Unknown(_) => false,
    }
}

fn selector_matches_context(
    context: &MatchContext<'_>,
    element: NodeId,
    selector: &Selector,
    in_functional: bool,
) -> bool {
    if selector.compounds.is_empty() {
        return false;
    }
    selector.matches_at(context, element, selector.compounds.len() - 1, in_functional)
}

pub fn matches_selector(
    document: &Document,
    element: NodeId,
    selector: &str,
) -> Result<bool, SelectorError> {
    let list = SelectorList::parse(selector)?;
    Ok(list.matches(document, element))
}

pub fn query_selector_all(
    document: &Document,
    root: NodeId,
    selector: &str,
) -> Result<Vec<NodeId>, SelectorError> {
    let list = SelectorList::parse(selector)?;
    let context = MatchContext::with_scope(document, root);
    let mut result = Vec::new();
    for node in document.descendants_inclusive(root) {
        if matches!(document.kind(node), Some(NodeKind::Element(_)))
            && list.matches_with_context(&context, node)
        {
            result.push(node);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use apricus_dom::Document;

    fn build_document() -> (Document, NodeId, NodeId, NodeId, NodeId) {
        let mut document = Document::new();
        let root = document.root();
        let html = document.create_html_element("html");
        let body = document.create_html_element("body");
        let div = document.create_html_element("div");
        document.append_child(root, html);
        document.append_child(html, body);
        document.append_child(body, div);
        (document, html, body, div, root)
    }

    #[test]
    fn matches_combinators_right_to_left_and_attributes() {
        let (mut document, html, body, div, _) = build_document();
        document.set_attribute(div, "class", "a b");
        document.set_attribute(div, "data-x", "hello-world");
        document.set_attribute(html, "lang", "en-US");
        assert!(SelectorList::parse("html body > div.a.b").unwrap().matches(&document, div));
        assert!(SelectorList::parse("body div[data-x^=hello][data-x$=world]").unwrap().matches(&document, div));
        assert!(SelectorList::parse("html:lang(en) body div").unwrap().matches(&document, div));
        assert!(!SelectorList::parse("body > div + p").unwrap().matches(&document, div));
        assert!(SelectorList::parse("html:root").unwrap().matches(&document, html));
        assert!(!SelectorList::parse("body:root").unwrap().matches(&document, body));
    }

    #[test]
    fn specificity_matches_selector_rules() {
        assert_eq!(Selector::parse("#id.a[b]:hover span").unwrap().specificity(), Specificity::new(1, 3, 1));
        assert_eq!(Selector::parse(":where(#id.a) div").unwrap().specificity(), Specificity::new(0, 0, 1));
        assert_eq!(Selector::parse(":is(#id, .a)").unwrap().specificity(), Specificity::new(1, 0, 0));
        assert_eq!(Selector::parse(":nth-child(2n+1 of .a, #b)").unwrap().specificity(), Specificity::new(1, 1, 0));
    }

    #[test]
    fn quirks_mode_class_and_id_matching_is_ascii_case_insensitive() {
        let mut document = Document::new();
        let root = document.root();
        let div = document.create_html_element("div");
        document.append_child(root, div);
        document.set_attribute(div, "class", "Foo");
        document.set_attribute(div, "id", "Bar");
        document.set_quirks_mode(QuirksMode::NoQuirks);
        assert!(!SelectorList::parse(".foo").unwrap().matches(&document, div));
        assert!(!SelectorList::parse("#bar").unwrap().matches(&document, div));
        document.set_quirks_mode(QuirksMode::Quirks);
        assert!(SelectorList::parse(".foo").unwrap().matches(&document, div));
        assert!(SelectorList::parse("#bar").unwrap().matches(&document, div));
        assert!(SelectorList::parse(".FOO").unwrap().matches(&document, div));
        document.set_quirks_mode(QuirksMode::LimitedQuirks);
        assert!(!SelectorList::parse(".foo").unwrap().matches(&document, div));
    }

    #[test]
    fn structural_and_logical_pseudo_classes_match() {
        let mut document = Document::new();
        let root = document.root();
        let ul = document.create_html_element("ul");
        document.append_child(root, ul);
        let mut items = Vec::new();
        for index in 0..4 {
            let li = document.create_html_element("li");
            document.set_attribute(li, "class", &format!("item i{index}"));
            document.append_child(ul, li);
            items.push(li);
        }
        let first = SelectorList::parse("li:first-child").unwrap();
        let second = SelectorList::parse("li:nth-child(2)").unwrap();
        let even = SelectorList::parse("li:nth-child(2n)").unwrap();
        let last = SelectorList::parse("li:last-child").unwrap();
        let of = SelectorList::parse("li:nth-child(2 of .item)").unwrap();
        assert!(first.matches(&document, items[0]));
        assert!(second.matches(&document, items[1]));
        assert!(even.matches(&document, items[1]));
        assert!(!even.matches(&document, items[0]));
        assert!(last.matches(&document, items[3]));
        assert!(of.matches(&document, items[1]));
        assert!(SelectorList::parse("ul:has(> li.i2)").unwrap().matches(&document, ul));
        assert!(!SelectorList::parse("ul:has(> li.missing)").unwrap().matches(&document, ul));
        assert!(SelectorList::parse("li:is(.i1, #none)").unwrap().matches(&document, items[1]));
        assert!(SelectorList::parse("li:not(.i1)").unwrap().matches(&document, items[0]));
        assert!(!SelectorList::parse("li:not(.i1)").unwrap().matches(&document, items[1]));
        assert!(SelectorList::parse("ul:empty").is_ok());
    }

    #[test]
    fn ancestor_bloom_filter_rejects_non_ancestors_and_keeps_matches() {
        let (mut document, html, body, div, _) = build_document();
        document.set_attribute(body, "class", "wrapper");
        let filter = AncestorBloomFilter::for_element(&document, div);
        let context = MatchContext::new(&document).with_ancestor_filter(&filter);
        assert!(SelectorList::parse("body.wrapper div").unwrap().matches_with_context(&context, div));
        assert!(!SelectorList::parse("section.missing div").unwrap().matches_with_context(&context, div));
        assert!(!SelectorList::parse("html > span").unwrap().matches_with_context(&context, div));
        let _ = html;
    }

    #[test]
    fn invalid_selectors_are_rejected_without_panicking() {
        for selector in ["", ",", "div >", "div > > span", "#123", ".a[", ":nth-child(1 of)", ":nth-child(1 n)", ":not()"] {
            assert!(SelectorList::parse(selector).is_err(), "{selector}");
        }
        for selector in [":is(.valid, ::bad??)", ":where(##)", ":has()", "div]]"] {
            let _ = SelectorList::parse(selector);
        }
    }
}
