use clew::{
    Model, ModelContentObserver, ModelError, ModelErrorKind, ModelRequest, ModelResponse,
    ModelSample, ProductionModel,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub(super) enum Backend {
    Replay(VecDeque<ModelResponse>),
    Live(Box<ProductionModel>),
}
#[derive(Clone)]
pub(super) struct Budget {
    pub samples: Arc<AtomicUsize>,
    pub exceeded: Arc<AtomicBool>,
    pub maximum: usize,
}
impl Budget {
    pub fn new(maximum: usize) -> Self {
        Self {
            samples: Default::default(),
            exceeded: Default::default(),
            maximum,
        }
    }
}
pub(super) struct EvalModel {
    pub backend: Backend,
    pub budget: Budget,
}
impl EvalModel {
    pub fn replay(script: Vec<ModelResponse>, budget: Budget) -> Self {
        Self {
            backend: Backend::Replay(script.into()),
            budget,
        }
    }
    fn admit(&self) -> Result<(), ModelError> {
        let count = self.budget.samples.load(Ordering::Relaxed);
        if count >= self.budget.maximum {
            self.budget.exceeded.store(true, Ordering::Relaxed);
            return Err(ModelError::new(
                ModelErrorKind::RequestRejected,
                "eval sample budget exhausted",
            ));
        }
        self.budget.samples.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn replay_sample(script: &mut VecDeque<ModelResponse>) -> Result<ModelSample, ModelError> {
        script
            .pop_front()
            .map(ModelSample::without_usage)
            .ok_or_else(|| {
                ModelError::new(ModelErrorKind::InvalidResponse, "eval replay exhausted")
            })
    }
}
impl Model for EvalModel {
    fn sampling_scope(&self) -> Option<Box<dyn Send>> {
        match &self.backend {
            Backend::Live(model) => model.sampling_scope(),
            _ => None,
        }
    }
    fn project_rule_projection_scope(&self) -> Option<String> {
        match &self.backend {
            Backend::Live(model) => model.project_rule_projection_scope(),
            _ => None,
        }
    }
    fn capabilities(&self) -> clew::ModelCapabilities {
        match &self.backend {
            Backend::Live(model) => model.capabilities(),
            _ => Default::default(),
        }
    }
    fn supports_user_images(&self) -> bool {
        match &self.backend {
            Backend::Live(model) => model.supports_user_images(),
            _ => false,
        }
    }
    fn supports_tool_images(&self) -> bool {
        match &self.backend {
            Backend::Live(model) => model.supports_tool_images(),
            _ => false,
        }
    }
    fn supports_incremental_tool_declarations(&self) -> bool {
        match &self.backend {
            Backend::Live(model) => model.supports_incremental_tool_declarations(),
            _ => false,
        }
    }
    fn supports_mcp_tool_dispatch(&self) -> bool {
        match &self.backend {
            Backend::Live(model) => model.supports_mcp_tool_dispatch(),
            _ => false,
        }
    }
    fn supports_new_context_compaction(&self) -> bool {
        match &self.backend {
            Backend::Live(model) => model.supports_new_context_compaction(),
            _ => false,
        }
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        match &self.backend {
            Backend::Live(model) => model.estimate_request_tokens(request),
            _ => None,
        }
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        self.admit()?;
        match &mut self.backend {
            Backend::Live(model) => model.sample_with_usage(request).await,
            Backend::Replay(script) => Self::replay_sample(script),
        }
    }
    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        self.admit()?;
        match &mut self.backend {
            Backend::Live(model) => model.sample_observed(request, observer).await,
            Backend::Replay(script) => {
                observer.request_started();
                Self::replay_sample(script)
            }
        }
    }
}
