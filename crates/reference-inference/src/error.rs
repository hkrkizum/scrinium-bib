/// A worker can fail while reading a frame, loading files or running an engine.
pub type NativeResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
