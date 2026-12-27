use apricus_dom::{Document, NodeKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AncestorBloomFilter {
    bits: [u64; 8],
}

impl Default for AncestorBloomFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl AncestorBloomFilter {
    pub fn new() -> Self {
        Self { bits: [0; 8] }
    }

    fn hash_bytes(bytes: &[u8], seed: u64) -> u64 {
        let mut hash = seed ^ 0xcbf29ce484222325;
        for byte in bytes {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xff51afd7ed558ccd);
        hash ^= hash >> 33;
        hash
    }

    fn normalized_bytes(value: &str) -> Vec<u8> {
        value
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
            .collect()
    }

    fn positions(value: &str) -> [usize; 4] {
        let bytes = Self::normalized_bytes(value);
        let mut positions = [0usize; 4];
        for (index, slot) in positions.iter_mut().enumerate() {
            let hash = Self::hash_bytes(&bytes, 0x9e3779b97f4a7c15u64.wrapping_mul(index as u64 + 1));
            *slot = (hash % (Self::bit_count() as u64)) as usize;
        }
        positions
    }

    const fn bit_count() -> usize {
        512
    }

    pub fn clear(&mut self) {
        self.bits = [0; 8];
    }

    pub fn insert(&mut self, value: &str) {
        for position in Self::positions(value) {
            self.bits[position / 64] |= 1u64 << (position % 64);
        }
    }

    pub fn insert_tag(&mut self, tag: &str) {
        self.insert(tag);
    }

    pub fn insert_class(&mut self, class: &str) {
        self.insert(class);
    }

    pub fn might_contain(&self, value: &str) -> bool {
        Self::positions(value)
            .iter()
            .all(|position| (self.bits[position / 64] & (1u64 << (position % 64))) != 0)
    }

    pub fn might_contain_tag(&self, tag: &str) -> bool {
        self.might_contain(tag)
    }

    pub fn might_contain_class(&self, class: &str) -> bool {
        self.might_contain(class)
    }

    pub fn insert_element(&mut self, document: &Document, element: apricus_dom::NodeId) {
        let Some(name) = document.local_name(element) else {
            return;
        };
        self.insert_tag(name);
        if let Some(classes) = document.attribute(element, "class") {
            for class in classes.split_ascii_whitespace() {
                self.insert_class(class);
            }
        }
    }

    pub fn for_element(document: &Document, element: apricus_dom::NodeId) -> Self {
        let mut filter = Self::new();
        for ancestor in document.ancestors(element) {
            if matches!(document.kind(ancestor), Some(NodeKind::Element(_))) {
                filter.insert_element(document, ancestor);
            }
        }
        filter
    }

    pub fn bit_len(&self) -> usize {
        Self::bit_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bloom_filter_has_no_false_negatives() {
        let mut filter = AncestorBloomFilter::new();
        filter.insert_tag("div");
        filter.insert_class("target");
        assert!(filter.might_contain_tag("DIV"));
        assert!(filter.might_contain_class("Target"));
        assert!(filter.might_contain("target"));
        for index in 0..200 {
            let value = format!("missing-{index}");
            if !filter.might_contain(&value) {
                assert!(!filter.might_contain_tag(&value));
            }
        }
        filter.clear();
        assert!(!filter.might_contain_tag("div"));
        assert!(!filter.might_contain_class("target"));
    }
}
