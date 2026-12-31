//! Reserve CPU for writing. Manual limits remain available for unusual hosts.
#[derive(Clone, Copy)]
pub(crate) enum Budget {
    Writing,
    Balanced,
    Burst,
}
impl Budget {
    pub(crate) fn threads(self, cores: usize) -> usize {
        match self {
            Self::Writing => cores / 2,
            Self::Balanced => cores.saturating_sub(1),
            Self::Burst => cores,
        }
        .clamp(1, 64)
    }
    pub(crate) fn current(self) -> usize {
        self.threads(std::thread::available_parallelism().map_or(1, usize::from))
    }
}
