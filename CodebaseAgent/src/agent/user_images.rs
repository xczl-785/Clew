//! Explicit image input belongs to the live task and its exact History occurrence.
//! No bytes survive task completion, failure, cancellation or restore.
use super::*;
use crate::user_image::PreparedUserImage;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct UserTurnImages {
    history_index: usize,
    input_id: String,
    images: Vec<PreparedUserImage>,
}

impl UserTurnImages {
    pub(super) fn new(
        history_index: usize,
        input_id: &str,
        images: Vec<PreparedUserImage>,
    ) -> Self {
        Self {
            history_index,
            input_id: input_id.to_owned(),
            images,
        }
    }

    pub(super) fn input_id(&self) -> &str {
        &self.input_id
    }

    pub(super) fn attach(&self, request: ModelRequest) -> ModelRequest {
        if self.images.is_empty() {
            return request;
        }
        request.with_user_images(HashMap::from([(self.history_index, self.images.clone())]))
    }

    pub(super) fn preserved(
        &self,
        request: &ModelRequest,
    ) -> Option<(usize, crate::thread_store::PreservedImageInput)> {
        request.user_images_at(self.history_index)?;
        let HistoryEntry::UserMessageWithImages {
            content,
            attachments,
        } = &request.history()[self.history_index]
        else {
            return None;
        };
        Some((
            self.history_index,
            crate::thread_store::PreservedImageInput {
                content: content.clone(),
                attachments: attachments.clone(),
            },
        ))
    }

    pub(super) fn rebase(&mut self, index: usize) {
        self.history_index = index;
    }
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn supports_user_images(&self) -> bool {
        self.model.supports_user_images()
    }

    pub(super) fn user_image_request(
        &self,
        plain: PreparedModelRequest,
        estimate: Option<u64>,
        images: &UserTurnImages,
    ) -> Result<PreparedModelRequest, TurnError> {
        if images.images.is_empty() {
            return Ok(plain);
        }
        let request = images.attach(plain.request);
        if !request.has_user_images() {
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
