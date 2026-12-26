use crate::node::{
    Attribute, Doctype, ElementData, Namespace, NodeData, NodeId, NodeKind, QuirksMode,
    GENERATION_MASK, INDEX_MASK,
};
use crate::symbol::{Interner, Symbol};
use crate::traversal::{AncestorIter, ChildIter, DescendantIter};

#[derive(Debug)]
struct Slot {
    generation: u16,
    data: Option<NodeData>,
}

#[derive(Debug)]
pub struct Document {
    slots: Vec<Slot>,
    free: Vec<u32>,
    root: NodeId,
    interner: Interner,
    pub quirks_mode: QuirksMode,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        let mut document = Self {
            slots: Vec::new(),
            free: Vec::new(),
            root: NodeId(0),
            interner: Interner::new(),
            quirks_mode: QuirksMode::NoQuirks,
        };
        let root = document.allocate(NodeKind::Document);
        document.root = root;
        document
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn document_node(&self) -> NodeId {
        self.root
    }

    pub fn quirks_mode(&self) -> QuirksMode {
        self.quirks_mode
    }

    pub fn set_quirks_mode(&mut self, mode: QuirksMode) {
        self.quirks_mode = mode;
    }

    fn allocate(&mut self, kind: NodeKind) -> NodeId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            let id = NodeId::from_parts(index, slot.generation);
            slot.data = Some(NodeData::new(kind));
            return id;
        }
        let index = self.slots.len();
        assert!(
            index <= INDEX_MASK as usize,
            "apricus-dom arena exceeded maximum node count"
        );
        let id = NodeId::from_parts(index as u32, 0);
        self.slots.push(Slot {
            generation: 0,
            data: Some(NodeData::new(kind)),
        });
        id
    }

    fn release(&mut self, index: usize) {
        let slot = &mut self.slots[index];
        if slot.data.take().is_some() {
            slot.generation = (slot.generation + 1) & GENERATION_MASK;
            self.free.push(index as u32);
        }
    }

    fn slot(&self, id: NodeId) -> Option<&Slot> {
        self.slots
            .get(id.index())
            .filter(|slot| slot.generation == id.generation() && slot.data.is_some())
    }

    fn slot_mut(&mut self, id: NodeId) -> Option<&mut Slot> {
        let generation = id.generation();
        self.slots
            .get_mut(id.index())
            .filter(|slot| slot.generation == generation && slot.data.is_some())
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.slot(id).is_some()
    }

    pub fn get(&self, id: NodeId) -> Option<&NodeData> {
        self.slot(id).and_then(|slot| slot.data.as_ref())
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut NodeData> {
        self.slot_mut(id).and_then(|slot| slot.data.as_mut())
    }

    pub fn node(&self, id: NodeId) -> Option<&NodeData> {
        self.get(id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut NodeData> {
        self.get_mut(id)
    }

    pub fn kind(&self, id: NodeId) -> Option<&NodeKind> {
        self.get(id).map(|node| &node.kind)
    }

    pub fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn intern(&mut self, value: &str) -> Symbol {
        self.interner.intern(value)
    }

    pub fn resolve(&self, symbol: Symbol) -> &str {
        self.interner.resolve(symbol).unwrap_or("")
    }

    pub fn interner(&self) -> &Interner {
        &self.interner
    }

    pub fn create_element(&mut self, name: &str, namespace: Namespace) -> NodeId {
        let symbol = self.interner.intern(name);
        self.create_element_with_symbol(symbol, namespace)
    }

    pub fn create_html_element(&mut self, name: &str) -> NodeId {
        self.create_element(name, Namespace::Html)
    }

    pub fn create_element_with_symbol(&mut self, name: Symbol, namespace: Namespace) -> NodeId {
        self.allocate(NodeKind::Element(ElementData::new(name, namespace)))
    }

    pub fn create_element_with_symbol_and_attributes(
        &mut self,
        name: Symbol,
        namespace: Namespace,
        attributes: Vec<Attribute>,
    ) -> NodeId {
        let mut data = ElementData::new(name, namespace);
        data.attributes = attributes;
        self.allocate(NodeKind::Element(data))
    }

    pub fn create_element_ns(&mut self, name: &str, namespace: Namespace) -> NodeId {
        self.create_element(name, namespace)
    }

    pub fn create_text(&mut self, text: &str) -> NodeId {
        self.allocate(NodeKind::Text(text.to_owned()))
    }

    pub fn create_comment(&mut self, text: &str) -> NodeId {
        self.allocate(NodeKind::Comment(text.to_owned()))
    }

    pub fn create_doctype(&mut self, doctype: Doctype) -> NodeId {
        self.allocate(NodeKind::DocumentType(doctype))
    }

    pub fn create_processing_instruction(&mut self, target: &str, data: &str) -> NodeId {
        self.allocate(NodeKind::ProcessingInstruction {
            target: target.to_owned(),
            data: data.to_owned(),
        })
    }

    pub fn create_document_fragment(&mut self) -> NodeId {
        self.allocate(NodeKind::DocumentFragment)
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(|node| node.parent)
    }

    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(|node| node.first_child)
    }

    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(|node| node.last_child)
    }

    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(|node| node.prev_sibling)
    }

    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(|node| node.next_sibling)
    }

    pub fn children(&self, id: NodeId) -> ChildIter<'_> {
        ChildIter::new(self, self.first_child(id))
    }

    pub fn ancestors(&self, id: NodeId) -> AncestorIter<'_> {
        AncestorIter::new(self, self.parent(id))
    }

    pub fn descendants(&self, id: NodeId) -> DescendantIter<'_> {
        DescendantIter::new(self, id, false)
    }

    pub fn descendants_inclusive(&self, id: NodeId) -> DescendantIter<'_> {
        DescendantIter::new(self, id, true)
    }

    pub fn children_vec(&self, id: NodeId) -> Vec<NodeId> {
        self.children(id).collect()
    }

    pub fn is_ancestor_of(&self, ancestor: NodeId, descendant: NodeId) -> bool {
        if !self.contains(ancestor) || !self.contains(descendant) {
            return false;
        }
        let mut current = self.parent(descendant);
        while let Some(node) = current {
            if node == ancestor {
                return true;
            }
            current = self.parent(node);
        }
        false
    }

    pub fn detach(&mut self, id: NodeId) -> bool {
        let (parent, prev, next) = match self.get(id) {
            Some(node) => (node.parent, node.prev_sibling, node.next_sibling),
            None => return false,
        };
        let Some(parent) = parent else {
            return false;
        };
        if let Some(prev) = prev {
            if let Some(node) = self.get_mut(prev) {
                node.next_sibling = next;
            }
        } else if let Some(node) = self.get_mut(parent) {
            node.first_child = next;
        }
        if let Some(next) = next {
            if let Some(node) = self.get_mut(next) {
                node.prev_sibling = prev;
            }
        } else if let Some(node) = self.get_mut(parent) {
            node.last_child = prev;
        }
        if let Some(node) = self.get_mut(id) {
            node.parent = None;
            node.prev_sibling = None;
            node.next_sibling = None;
        }
        true
    }

    pub fn remove_from_parent(&mut self, id: NodeId) -> bool {
        self.detach(id)
    }

    pub fn append_child(&mut self, parent: NodeId, child: NodeId) -> bool {
        if parent == child || child == self.root {
            return false;
        }
        if !self.contains(parent) || !self.contains(child) {
            return false;
        }
        if self.is_ancestor_of(child, parent) {
            return false;
        }
        self.detach(child);
        let old_last = self.last_child(parent);
        if let Some(node) = self.get_mut(child) {
            node.parent = Some(parent);
            node.prev_sibling = old_last;
            node.next_sibling = None;
        }
        if let Some(last) = old_last {
            if let Some(node) = self.get_mut(last) {
                node.next_sibling = Some(child);
            }
        }
        if let Some(node) = self.get_mut(parent) {
            if old_last.is_none() {
                node.first_child = Some(child);
            }
            node.last_child = Some(child);
        }
        true
    }

    pub fn reparent(&mut self, child: NodeId, new_parent: NodeId) -> bool {
        self.append_child(new_parent, child)
    }

    pub fn reparent_before(
        &mut self,
        child: NodeId,
        new_parent: NodeId,
        reference: NodeId,
    ) -> bool {
        self.insert_before(new_parent, child, Some(reference))
    }

    pub fn insert_before(
        &mut self,
        parent: NodeId,
        child: NodeId,
        reference: Option<NodeId>,
    ) -> bool {
        let Some(reference) = reference else {
            return self.append_child(parent, child);
        };
        if child == reference {
            return self.contains(child) && self.parent(reference) == Some(parent);
        }
        if parent == child || child == self.root {
            return false;
        }
        if !self.contains(parent) || !self.contains(child) {
            return false;
        }
        if self.parent(reference) != Some(parent) {
            return false;
        }
        if self.is_ancestor_of(child, parent) {
            return false;
        }
        self.detach(child);
        let prev = self.prev_sibling(reference);
        if let Some(node) = self.get_mut(child) {
            node.parent = Some(parent);
            node.prev_sibling = prev;
            node.next_sibling = Some(reference);
        }
        if let Some(prev) = prev {
            if let Some(node) = self.get_mut(prev) {
                node.next_sibling = Some(child);
            }
        } else if let Some(node) = self.get_mut(parent) {
            node.first_child = Some(child);
        }
        if let Some(node) = self.get_mut(reference) {
            node.prev_sibling = Some(child);
        }
        true
    }

    pub fn remove(&mut self, id: NodeId) -> bool {
        if id == self.root || !self.contains(id) {
            return false;
        }
        self.detach(id);
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(node) = self.get(current) {
                let mut child = node.first_child;
                while let Some(next) = child {
                    let sibling = self.next_sibling(next);
                    stack.push(next);
                    child = sibling;
                }
            }
            self.release(current.index());
        }
        true
    }

    pub fn append_text(&mut self, parent: NodeId, text: &str) -> NodeId {
        if let Some(last) = self.last_child(parent) {
            if let Some(node) = self.get_mut(last) {
                if let NodeKind::Text(existing) = &mut node.kind {
                    existing.push_str(text);
                    return last;
                }
            }
        }
        let text_node = self.create_text(text);
        self.append_child(parent, text_node);
        text_node
    }

    pub fn insert_text_before(
        &mut self,
        parent: NodeId,
        text: &str,
        reference: Option<NodeId>,
    ) -> NodeId {
        let Some(reference) = reference else {
            return self.append_text(parent, text);
        };
        if let Some(prev) = self.prev_sibling(reference) {
            if let Some(node) = self.get_mut(prev) {
                if let NodeKind::Text(existing) = &mut node.kind {
                    existing.push_str(text);
                    return prev;
                }
            }
        }
        let text_node = self.create_text(text);
        self.insert_before(parent, text_node, Some(reference));
        text_node
    }

    pub fn element(&self, id: NodeId) -> Option<&ElementData> {
        self.get(id).and_then(NodeData::element)
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut ElementData> {
        self.get_mut(id).and_then(NodeData::element_mut)
    }

    pub fn local_name(&self, id: NodeId) -> Option<&str> {
        self.element(id).map(|element| self.resolve(element.name))
    }

    pub fn namespace(&self, id: NodeId) -> Option<Namespace> {
        self.element(id).map(|element| element.namespace)
    }

    pub fn is_html_element_named(&self, id: NodeId, name: &str) -> bool {
        self.element(id).is_some_and(|element| {
            element.namespace == Namespace::Html && self.resolve(element.name) == name
        })
    }

    pub fn is_element_named(&self, id: NodeId, namespace: Namespace, name: &str) -> bool {
        self.element(id).is_some_and(|element| {
            element.namespace == namespace && self.resolve(element.name) == name
        })
    }

    pub fn attributes(&self, id: NodeId) -> &[Attribute] {
        self.element(id)
            .map(|element| element.attributes.as_slice())
            .unwrap_or(&[])
    }

    pub fn attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        self.element(id).and_then(|element| {
            element
                .attributes
                .iter()
                .find(|attribute| {
                    attribute.namespace == Namespace::None && self.resolve(attribute.name) == name
                })
                .map(|attribute| attribute.value.as_str())
        })
    }

    pub fn attribute_ns(&self, id: NodeId, namespace: Namespace, name: &str) -> Option<&str> {
        self.element(id).and_then(|element| {
            element
                .attributes
                .iter()
                .find(|attribute| {
                    attribute.namespace == namespace && self.resolve(attribute.name) == name
                })
                .map(|attribute| attribute.value.as_str())
        })
    }

    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: &str) -> bool {
        let symbol = self.interner.intern(name);
        self.set_attribute_with_namespace(id, symbol, Namespace::None, value)
    }

    pub fn set_attribute_with_namespace(
        &mut self,
        id: NodeId,
        name: Symbol,
        namespace: Namespace,
        value: &str,
    ) -> bool {
        let Some(element) = self.element_mut(id) else {
            return false;
        };
        if let Some(existing) = element
            .attributes
            .iter_mut()
            .find(|attribute| attribute.name == name && attribute.namespace == namespace)
        {
            existing.value.clear();
            existing.value.push_str(value);
        } else {
            element
                .attributes
                .push(Attribute::with_namespace(name, namespace, value.to_owned()));
        }
        true
    }

    pub fn add_attributes_if_missing(&mut self, id: NodeId, attributes: &[Attribute]) -> bool {
        if self.element(id).is_none() {
            return false;
        }
        for attribute in attributes {
            let exists = self.element(id).is_some_and(|element| {
                element.attributes.iter().any(|existing| {
                    existing.name == attribute.name && existing.namespace == attribute.namespace
                })
            });
            if !exists {
                if let Some(element) = self.element_mut(id) {
                    element.attributes.push(attribute.clone());
                }
            }
        }
        true
    }

    pub fn template_contents(&self, id: NodeId) -> Option<NodeId> {
        self.element(id)
            .and_then(|element| element.template_contents)
    }

    pub fn ensure_template_contents(&mut self, id: NodeId) -> NodeId {
        if let Some(existing) = self.template_contents(id) {
            return existing;
        }
        let contents = self.create_document_fragment();
        if let Some(element) = self.element_mut(id) {
            element.template_contents = Some(contents);
        }
        contents
    }

    pub fn set_template_contents(&mut self, id: NodeId, contents: NodeId) -> bool {
        let Some(element) = self.element_mut(id) else {
            return false;
        };
        element.template_contents = Some(contents);
        true
    }

    pub fn live_node_ids(&self) -> Vec<NodeId> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                slot.data
                    .as_ref()
                    .map(|_| NodeId::from_parts(index as u32, slot.generation))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(document: &Document, id: NodeId) -> &str {
        match document.kind(id) {
            Some(NodeKind::Text(text)) => text,
            _ => panic!("node is not text"),
        }
    }

    #[test]
    fn inserts_and_traverses_children_in_order() {
        let mut document = Document::new();
        let root = document.root();
        let div = document.create_html_element("div");
        let a = document.create_text("a");
        let b = document.create_text("b");
        let c = document.create_text("c");
        assert!(document.append_child(root, div));
        assert!(document.append_child(div, a));
        assert!(document.append_child(div, c));
        assert!(document.insert_before(div, b, Some(c)));
        assert_eq!(document.first_child(div), Some(a));
        assert_eq!(document.last_child(div), Some(c));
        assert_eq!(document.parent(a), Some(div));
        assert_eq!(document.prev_sibling(b), Some(a));
        assert_eq!(document.next_sibling(b), Some(c));
        let collected: Vec<NodeId> = document.children(div).collect();
        assert_eq!(collected, vec![a, b, c]);
        let all: Vec<NodeId> = document.descendants_inclusive(root).collect();
        assert_eq!(all, vec![root, div, a, b, c]);
        let texts: Vec<&str> = document
            .descendants(div)
            .map(|id| text_of(&document, id))
            .collect();
        assert_eq!(texts, vec!["a", "b", "c"]);
        assert_eq!(document.descendants(div).count(), 3);
    }

    #[test]
    fn detaching_and_reparenting_update_all_links() {
        let mut document = Document::new();
        let root = document.root();
        let first = document.create_html_element("div");
        let second = document.create_html_element("section");
        let a = document.create_text("a");
        let b = document.create_text("b");
        let c = document.create_text("c");
        document.append_child(root, first);
        document.append_child(root, second);
        document.append_child(first, a);
        document.append_child(first, b);
        document.append_child(first, c);
        assert!(document.detach(b));
        assert_eq!(document.parent(b), None);
        assert_eq!(document.prev_sibling(b), None);
        assert_eq!(document.next_sibling(b), None);
        assert_eq!(document.next_sibling(a), Some(c));
        assert_eq!(document.prev_sibling(c), Some(a));
        assert!(document.reparent(b, second));
        assert_eq!(document.parent(b), Some(second));
        assert_eq!(document.children_vec(first), vec![a, c]);
        assert_eq!(document.children_vec(second), vec![b]);
        assert!(document.reparent_before(c, second, b));
        assert_eq!(document.children_vec(first), vec![a]);
        assert_eq!(document.children_vec(second), vec![c, b]);
        assert!(!document.reparent(first, a));
        assert!(!document.append_child(second, second));
        assert!(!document.append_child(c, root));
    }

    #[test]
    fn removal_frees_subtrees_and_invalidates_stale_ids() {
        let mut document = Document::new();
        let root = document.root();
        let parent = document.create_html_element("div");
        let child = document.create_html_element("span");
        let grandchild = document.create_text("x");
        let sibling = document.create_html_element("p");
        document.append_child(root, parent);
        document.append_child(parent, child);
        document.append_child(child, grandchild);
        document.append_child(root, sibling);
        let baseline = document.len();
        assert!(document.remove(parent));
        assert!(!document.contains(parent));
        assert!(!document.contains(child));
        assert!(!document.contains(grandchild));
        assert_eq!(document.parent(sibling), Some(root));
        assert_eq!(document.first_child(root), Some(sibling));
        assert_eq!(document.len(), baseline - 3);
        assert!(!document.remove(parent));
        let recycled_a = document.create_html_element("article");
        let recycled_b = document.create_html_element("aside");
        assert_ne!(recycled_a, parent);
        assert_ne!(recycled_b, child);
        assert!(document.contains(recycled_a));
        assert_eq!(document.capacity(), baseline);
        assert!(!document.append_child(parent, recycled_a));
    }

    #[test]
    fn text_append_coalesces_adjacent_nodes() {
        let mut document = Document::new();
        let root = document.root();
        let p = document.create_html_element("p");
        document.append_child(root, p);
        let first = document.append_text(p, "hel");
        let second = document.append_text(p, "lo");
        assert_eq!(first, second);
        let br = document.create_html_element("br");
        document.append_child(p, br);
        let third = document.append_text(p, "world");
        assert_ne!(third, first);
        assert_eq!(document.children_vec(p), vec![first, br, third]);
        assert_eq!(text_of(&document, first), "hello");
        assert_eq!(text_of(&document, third), "world");
    }

    #[test]
    fn interner_round_trips_symbols_and_attributes() {
        let mut document = Document::new();
        let div = document.create_html_element("div");
        let id1 = document.intern("data-value");
        let id2 = document.intern("data-value");
        assert_eq!(id1, id2);
        assert_eq!(document.resolve(id1), "data-value");
        assert!(document.set_attribute(div, "data-value", "42"));
        assert!(document.set_attribute(div, "data-value", "43"));
        assert_eq!(document.attribute(div, "data-value"), Some("43"));
        assert_eq!(document.attributes(div).len(), 1);
        assert_eq!(document.attributes(div)[0].name, id1);
        let title = document.create_html_element("title");
        let contents = document.ensure_template_contents(div);
        assert_eq!(document.ensure_template_contents(div), contents);
        assert_eq!(document.parent(contents), None);
        assert!(document.append_child(contents, title));
        assert_eq!(document.children_vec(contents), vec![title]);
        assert_eq!(document.template_contents(div), Some(contents));
    }

    #[test]
    fn ancestor_iteration_is_cycle_free() {
        let mut document = Document::new();
        let root = document.root();
        let mut current = root;
        let mut ids = vec![root];
        for index in 0..32 {
            let next = document.create_html_element(&format!("n{index}"));
            document.append_child(current, next);
            ids.push(next);
            current = next;
        }
        let ancestors: Vec<NodeId> = document.ancestors(current).collect();
        let mut expected: Vec<NodeId> = ids[..ids.len() - 1].iter().rev().copied().collect();
        assert_eq!(ancestors, expected);
        assert!(document.is_ancestor_of(root, current));
        assert!(!document.is_ancestor_of(current, root));
        expected.reverse();
        assert_eq!(
            document.descendants_inclusive(root).collect::<Vec<_>>(),
            ids
        );
    }
}
