use crate::document::Document;
use crate::node::NodeId;

pub struct ChildIter<'a> {
    document: &'a Document,
    next: Option<NodeId>,
}

impl<'a> ChildIter<'a> {
    pub(crate) fn new(document: &'a Document, first: Option<NodeId>) -> Self {
        Self {
            document,
            next: first,
        }
    }
}

impl Iterator for ChildIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.next?;
        self.next = self.document.next_sibling(current);
        Some(current)
    }
}

pub struct AncestorIter<'a> {
    document: &'a Document,
    next: Option<NodeId>,
}

impl<'a> AncestorIter<'a> {
    pub(crate) fn new(document: &'a Document, next: Option<NodeId>) -> Self {
        Self { document, next }
    }
}

impl Iterator for AncestorIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.next?;
        self.next = self.document.parent(current);
        Some(current)
    }
}

pub struct DescendantIter<'a> {
    document: &'a Document,
    stack: Vec<NodeId>,
}

impl<'a> DescendantIter<'a> {
    pub(crate) fn new(document: &'a Document, root: NodeId, include_root: bool) -> Self {
        let mut stack = Vec::new();
        if document.contains(root) {
            if include_root {
                stack.push(root);
            } else {
                let mut children = Vec::new();
                let mut current = document.first_child(root);
                while let Some(child) = current {
                    children.push(child);
                    current = document.next_sibling(child);
                }
                stack.extend(children.into_iter().rev());
            }
        }
        Self { document, stack }
    }
}

impl Iterator for DescendantIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.stack.pop()?;
        let mut children = Vec::new();
        let mut child = self.document.first_child(current);
        while let Some(next) = child {
            children.push(next);
            child = self.document.next_sibling(next);
        }
        self.stack.extend(children.into_iter().rev());
        Some(current)
    }
}
