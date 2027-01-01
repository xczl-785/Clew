//! Explicit image input belongs to the live task and its exact History occurrence.
//! No bytes survive task completion, failure, cancellation or restore.
use super::*;
use crate::user_image::PreparedUserImage;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct UserTurnImages {
    inputs: Vec<LiveImageInput>,
}

struct LiveImageInput {
    history_index: usize,
    input_id: String,
    images: Vec<PreparedUserImage>,
}

impl UserTurnImages {
    pub(super) fn new(index: usize, id: &str, images: Vec<PreparedUserImage>) -> Self {
        let mut owner = Self::default();
        owner.insert(index, id, images);
        owner
    }

    // Called only after this exact input occurrence is durably recorded.
    pub(super) fn insert(&mut self, index: usize, id: &str, images: Vec<PreparedUserImage>) {
        if !images.is_empty() {
            self.inputs.push(LiveImageInput {
                history_index: index,
                input_id: id.into(),
                images,
            });
        }
    }

    pub(super) fn input_id(&self, index: usize) -> Option<&str> {
        self.inputs
            .iter()
            .find(|input| input.history_index == index)
            .map(|input| input.input_id.as_str())
    }

    pub(super) fn attach(&self, request: ModelRequest) -> ModelRequest {
        request.with_user_images(
            self.inputs
                .iter()
                .map(|input| (input.history_index, input.images.clone()))
                .collect::<HashMap<_, _>>(),
        )
    }

    pub(super) fn preserved(
        &self,
        request: &ModelRequest,
    ) -> Vec<(usize, crate::thread_store::PreservedImageInput)> {
        self.inputs
            .iter()
            .filter_map(|input| {
                let index = input.history_index;
                request.user_images_at(index)?;
                let HistoryEntry::UserMessageWithImages {
                    content,
                    attachments,
                } = request.history().get(index)?
                else {
                    return None;
                };
                Some((
                    index,
                    crate::thread_store::PreservedImageInput {
                        content: content.clone(),
                        attachments: attachments.clone(),
                    },
                ))
            })
            .collect()
    }

    pub(super) fn rebase(&mut self, moved: &[(usize, usize)]) {
        self.inputs.retain_mut(|input| {
            let Some((_, new)) = moved.iter().find(|(old, _)| *old == input.history_index) else {
                tracing::debug!("image pixels dropped after history occurrence changed");
                return false;
            };
            input.history_index = *new;
            true
        });
    }
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn supports_user_images(&self) -> bool {
        self.model.capabilities().user_images
    }

    pub(super) fn user_image_request(
        &self,
        plain: PreparedModelRequest,
        estimate: Option<u64>,
        images: &UserTurnImages,
    ) -> Result<PreparedModelRequest, TurnError> {
        self.user_image_request_with_estimate(plain, estimate, images)
            .map(|(request, _)| request)
    }

    pub(super) fn user_image_request_with_estimate(
        &self,
        plain: PreparedModelRequest,
        estimate: Option<u64>,
        images: &UserTurnImages,
    ) -> Result<(PreparedModelRequest, Option<u64>), TurnError> {
        if images.inputs.is_empty() {
            return Ok((plain, estimate));
        }
        let request = images.attach(plain.request);
        // A stale pixel companion is optional during historical projection. The
        // durable attachment metadata still renders an unavailable-image marker.
        let media_estimate = self.model.estimate_request_tokens(&request);
        let estimated_tokens = match (media_estimate, estimate, plain.estimated_tokens) {
            (Some(with_images), Some(text), Some(hybrid)) => {
                Some(with_images.max(hybrid.saturating_add(with_images.saturating_sub(text))))
            }
            (value, _, _) => value,
        };
        Ok((
            PreparedModelRequest {
                encoded_bytes: request.encoded_size_bytes(),
                request,
                world_state: plain.world_state,
                estimated_tokens,
            },
            media_estimate,
        ))
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    #[test]
    fn stale_image_occurrences_are_dropped_without_panicking() {
        let mut images = UserTurnImages {
            inputs: vec![LiveImageInput {
                history_index: 999,
                input_id: "old".into(),
                images: vec![],
            }],
        };
        assert_eq!(images.input_id(2), None);
        let request = ModelRequest::new(
            String::new(),
            vec![HistoryEntry::UserMessage("text".into())],
            vec![],
        );
        assert!(images.preserved(&request).is_empty());
        images.rebase(&[]);
        assert!(images.inputs.is_empty());
    }
}
