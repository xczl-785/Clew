use crate::model::ModelRequest;

/// Temporary admission boundary until provider-aware context accounting and
/// automatic compaction are implemented. These are canonical request bytes,
/// not provider tokens, wire bytes, or a cumulative execution budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ContextLimit {
    limit_bytes: usize,
}

pub(super) struct ContextOverflow {
    pub limit_bytes: usize,
    pub actual_bytes: usize,
}

impl ContextLimit {
    pub fn new(limit_bytes: usize) -> Self {
        Self { limit_bytes }
    }

    pub fn limit_bytes(self) -> usize {
        self.limit_bytes
    }

    pub fn exceeded_by(self, request: &ModelRequest) -> Option<ContextOverflow> {
        let actual_bytes = request.encoded_size_bytes();
        (actual_bytes > self.limit_bytes).then_some(ContextOverflow {
            limit_bytes: self.limit_bytes,
            actual_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ContextLimit;
    use crate::model::ModelRequest;

    #[test]
    fn exact_capacity_is_allowed_but_one_byte_over_is_rejected() {
        let request = ModelRequest::new("中文 instructions".to_owned(), Vec::new(), Vec::new());
        let actual = request.encoded_size_bytes();
        assert!(ContextLimit::new(actual).exceeded_by(&request).is_none());
        let overflow = ContextLimit::new(actual - 1).exceeded_by(&request).unwrap();
        assert_eq!(overflow.actual_bytes, actual);
        assert_eq!(overflow.limit_bytes, actual - 1);
    }
}
