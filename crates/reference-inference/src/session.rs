//! A session owns one verified connection. Failed exchanges cannot be retried
//! on a stream where an earlier response might still be pending.
use super::model::{Model, unit};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

/// Send a request and read one reply from the same offline worker.
pub trait Transport {
    /// Return the reply as JSON. Observe cancellation during blocking I/O.
    fn exchange(&mut self, request: &Value, stop: &AtomicBool) -> Result<String, String>;
}

/// Verify the size and normalization of every row before scoring or caching.
pub fn check_vectors(
    rows: Vec<Vec<f32>>,
    n: usize,
    dimension: usize,
) -> Result<Vec<Vec<f32>>, String> {
    if n == 0 || rows.len() != n || rows.iter().any(|v| !unit(v, dimension)) {
        return Err("Invalid embedding shape, norm or value".into());
    }
    Ok(rows)
}

#[derive(Deserialize)]
struct Response {
    ready: Option<bool>,
    backend: Option<String>,
    peak_mib: Option<u64>,
    vectors: Option<Vec<Vec<f32>>>,
    error: Option<String>,
}

fn running(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Acquire) {
        return Err("Stopped".into());
    }
    Ok(())
}

fn request(
    transport: &mut impl Transport,
    msg: &Value,
    stop: &AtomicBool,
) -> Result<Response, String> {
    running(stop)?;
    let line = transport.exchange(msg, stop)?;
    running(stop)?;
    let response: Response = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    if let Some(reason) = response.error {
        return Err(reason);
    }
    Ok(response)
}

/// One probed worker with a fixed backend, vector size and request limit.
pub struct Session<T> {
    transport: Option<T>,
    dimension: usize,
    batch: usize,
    peak_mib: u64,
}

impl<T: Transport> Session<T> {
    /// Validate before opening the transport and require the selected backend.
    pub fn start(
        model: &Model,
        stop: &AtomicBool,
        open: impl FnOnce(&Model) -> Result<T, String>,
    ) -> Result<Self, String> {
        model.validate()?;
        running(stop)?;
        let profile = serde_json::to_value(model).map_err(|e| e.to_string())?;
        let mut transport = open(model)?;
        let ready = request(&mut transport, &profile, stop)?;
        if ready.ready != Some(true) || ready.backend.as_deref() != Some(model.backend()) {
            return Err("Embedding probe failed".into());
        }
        Ok(Self {
            transport: Some(transport),
            dimension: model.dimension,
            batch: model.request_limit(),
            peak_mib: ready.peak_mib.unwrap_or(0),
        })
    }

    /// Return the worker's measured peak during startup, or zero if unavailable.
    pub fn peak_mib(&self) -> u64 {
        self.peak_mib
    }

    /// Borrow a live transport for a host-specific check before reuse.
    pub fn transport_mut(&mut self) -> Option<&mut T> {
        self.transport.as_mut()
    }

    /// Send one bounded batch. Discard the transport on a failed exchange.
    pub fn encode(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() || texts.len() > self.batch {
            return Err("Invalid inference batch".into());
        }
        let mut transport = self.transport.take().ok_or("Worker unavailable")?;
        let response = request(&mut transport, &json!({"texts":texts}), stop)?;
        let rows = check_vectors(
            response.vectors.ok_or("Missing vectors")?,
            texts.len(),
            self.dimension,
        )?;
        self.transport = Some(transport);
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    struct Script<'a> {
        calls: &'a Cell<usize>,
        replies: std::vec::IntoIter<String>,
    }

    impl Transport for Script<'_> {
        fn exchange(&mut self, msg: &Value, _: &AtomicBool) -> Result<String, String> {
            if self.calls.get() == 0 {
                assert_eq!(msg["dimension"], 2);
            } else {
                assert_eq!(msg, &json!({"texts":["query"]}));
            }
            self.calls.set(self.calls.get() + 1);
            self.replies.next().ok_or_else(|| "No response".into())
        }
    }

    fn model() -> Result<Model, String> {
        let mut model = Model::preset(1, &std::env::temp_dir())?;
        model.dimension = 2;
        Ok(model)
    }

    #[test]
    fn cancelled_or_invalid_profile_does_not_open_the_transport() -> Result<(), String> {
        let mut m = model()?;
        let stop = AtomicBool::new(true);
        let starts = Cell::new(0);
        let open = |_: &Model| {
            starts.set(starts.get() + 1);
            Err::<Script<'_>, _>(String::from("Start failed"))
        };
        assert!(Session::start(&m, &stop, open).is_err());
        stop.store(false, Ordering::Release);
        m.dimension = 0;
        assert!(Session::start(&m, &stop, open).is_err());
        assert_eq!(starts.get(), 0);
        m.dimension = 2;
        assert!(matches!(Session::start(&m, &stop, open), Err(reason) if reason == "Start failed"));
        assert_eq!(starts.get(), 1);
        Ok(())
    }

    #[test]
    fn rejects_mismatched_probe_and_does_not_reuse_failed_exchanges() -> Result<(), String> {
        let m = model()?;
        let stop = AtomicBool::new(false);
        let calls = Cell::new(0);
        let script = |replies: Vec<String>| Script {
            calls: &calls,
            replies: replies.into_iter(),
        };
        let wrong = json!({"ready":true, "backend":"candle"}).to_string();
        assert!(Session::start(&m, &stop, |_| Ok(script(vec![wrong]))).is_err());
        assert_eq!(calls.get(), 1);
        for response in [
            json!({"vectors":[[0.0]]}),
            json!({"vectors":[[0.0, 0.0]]}),
            json!({"error":"Failed"}),
            json!({}),
        ] {
            calls.set(0);
            let ready = json!({"ready":true,"backend":m.backend(),"peak_mib":12});
            let mut session = Session::start(&m, &stop, |_| {
                Ok(script(vec![
                    ready.to_string(),
                    json!({"vectors":[[0.0, 1.0]]}).to_string(),
                    response.to_string(),
                ]))
            })?;
            assert_eq!(session.peak_mib(), 12);
            assert!(session.encode(&[], &stop).is_err());
            assert!(session.encode(&["a".into(), "b".into()], &stop).is_err());
            assert_eq!(calls.get(), 1);
            let text = ["query".into()];
            assert_eq!(session.encode(&text, &stop)?, [vec![0.0, 1.0]]);
            assert!(session.encode(&text, &stop).is_err());
            assert!(session.encode(&text, &stop).is_err());
            assert_eq!(calls.get(), 3);
        }
        Ok(())
    }

    #[test]
    fn rejects_empty_or_incomplete_worker_responses() {
        assert!(check_vectors(vec![], 0, 384).is_err());
        assert!(check_vectors(vec![vec![1.]], 2, 1).is_err());
        assert!(check_vectors(vec![vec![f32::NAN]], 1, 1).is_err());
        assert!(check_vectors(vec![vec![1., 0.]], 1, 2).is_ok());
    }
}
