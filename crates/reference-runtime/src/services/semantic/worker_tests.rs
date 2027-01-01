use crate::services::child;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Use only the production program and its line-delimited request protocol.
fn run(requests: &[Value], isolated: bool) -> Result<Vec<Value>> {
    let interpreter = std::env::var_os("SCRINIUM_EMBEDDING_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python.exe"
        } else {
            "python3"
        }
        .into()
    });
    let mut command = Command::new(interpreter);
    command.args(["-I", "-B", "-u"]);
    if isolated {
        command.arg("-S");
    }
    command.args(["-c", include_str!("../../../embedding.py")]);
    let (mut worker, mut input, output) = child::spawn(command)?;
    let reader = thread::spawn(move || {
        BufReader::new(output)
            .lines()
            .collect::<std::io::Result<Vec<_>>>()
    });
    for request in requests {
        writeln!(input, "{request}")?;
    }
    drop(input);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = worker.0.try_wait()? {
            if !status.success() {
                return Err("worker failed".into());
            }
            break;
        }
        if Instant::now() >= deadline {
            return Err("worker did not finish".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    reader
        .join()
        .map_err(|_| "worker output reader failed")??
        .iter()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

#[test]
fn bad_requests_do_not_echo_paths_or_paper_text() -> Result<()> {
    let replies = run(
        &[
            json!({"model":"/sensitive"}),
            json!({"texts":["sensitive"]}),
        ],
        true,
    )?;
    assert_eq!(replies.len(), 1);
    let message = replies[0]["error"].as_str().ok_or("missing error")?;
    assert!(!message.contains("sensitive"));
    assert!(!replies[0].to_string().contains("sensitive"));
    Ok(())
}

#[test]
fn offline_int8_session_handles_repeated_queries_and_different_lengths_when_requested() -> Result<()>
{
    let Some(folder) = std::env::var_os("SCRINIUM_TEST_ONNX_DIR").map(PathBuf::from) else {
        return Ok(());
    };
    let options = json!({
        "model":folder.join("model.onnx"), "tokenizer":folder.join("tokenizer.json"),
        "dimension":384,"max_length":512,"pooling":"mean","threads":1,"batch":2,"precision":"int8",
        "model_sha256":"dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
        "tokenizer_sha256":"0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
    });
    let texts = json!({"texts":[
        "query: \u{7761}\u{7720}\u{3068}\u{8a18}\u{61b6}",
        "passage: effects of sleep quality on memory consolidation"
    ]});
    let replies = run(&[options, texts.clone(), texts, json!({"texts":[]})], false)?;
    assert_eq!(replies.len(), 4);
    assert_eq!(replies[0]["ready"], true);
    assert!(replies[0].get("peak_mib").is_some());
    assert!(replies[1] == replies[2]);
    let vectors = replies[1]["vectors"].as_array().ok_or("missing vectors")?;
    assert_eq!(vectors.len(), 2);
    for vector in vectors {
        let values = vector.as_array().ok_or("invalid vector")?;
        assert_eq!(values.len(), 384);
        let mut norm = 0.0_f64;
        for value in values {
            norm = norm.hypot(value.as_f64().ok_or("invalid coordinate")?);
        }
        assert!((norm - 1.0).abs() < 5e-8);
    }
    assert!(replies[3].get("error").is_some());
    Ok(())
}
