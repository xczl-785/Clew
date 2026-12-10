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

    pub(super) fn input_id(&self, index: usize) -> &str {
        &self
            .inputs
            .iter()
            .find(|input| input.history_index == index)
            .expect("live image occurrence")
            .input_id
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
                } = &request.history()[index]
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
        for input in &mut self.inputs {
            input.history_index = moved
                .iter()
                .find(|(old, _)| *old == input.history_index)
                .expect("all live image occurrences retained")
                .1;
        }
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
        if images.inputs.is_empty() {
            return Ok(plain);
        }
        let request = images.attach(plain.request);
        if images
            .inputs
            .iter()
            .any(|input| request.user_images_at(input.history_index).is_none())
        {
            return Err(ModelError::new(
                ModelErrorKind::RequestRejected,
                "current image input no longer matches its history occurrence",
            )
            .into());
        }
        let media_estimate = self.model.estimate_request_tokens(&request);
        let estimated_tokens = match (media_estimate, estimate, plain.estimated_tokens) {
            (Some(with_images), Some(text), Some(hybrid)) => {
                Some(with_images.max(hybrid.saturating_add(with_images.saturating_sub(text))))
            }
            (value, _, _) => value,
        };
        Ok(PreparedModelRequest {
            encoded_bytes: request.encoded_size_bytes(),
            request,
            world_state: plain.world_state,
            estimated_tokens,
        })
    }
}
