//! Protocol peer for isolated runtime tests. Dispatch by the product's worker arguments.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Cursor, Read, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use zip::ZipArchive;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;
const LIMIT: usize = 32 * 1024 * 1024;

fn word(input: &mut impl Read) -> Test<u32> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn frame(input: &mut impl Read) -> Test<Vec<u8>> {
    let size = usize::try_from(word(input)?)?;
    if !(1..=LIMIT).contains(&size) {
        return Err("Bad fixture frame length".into());
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    Ok(data)
}

fn respond(output: &mut impl Write, data: &[u8]) -> Test {
    output.write_all(&u32::try_from(data.len())?.to_le_bytes())?;
    output.write_all(data)?;
    output.flush()?;
    Ok(())
}

fn wait_for_release(root: &Path) -> Test {
    fs::write(root.join("reading"), [])?;
    let start = Instant::now();
    while root.join("blocked").try_exists()? {
        if start.elapsed() >= Duration::from_secs(20) {
            return Err("Worker was not released".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn extract(root: &Path, input: &mut impl Read, output: &mut impl Write) -> Test {
    let name = root
        .file_name()
        .and_then(|x| x.to_str())
        .ok_or("missing fixture identity")?;
    let expected = format!("%PDF-1.7\n{name}\n%%EOF");
    let size: usize = serde_json::from_slice(&frame(input)?)?;
    if size != expected.len() {
        return Err("Wrong PDF size".into());
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    if data != expected.as_bytes() {
        return Err("Wrong PDF source".into());
    }
    wait_for_release(root)?;
    respond(output, br#"{"Ready":1}"#)?;
    if serde_json::from_slice::<Value>(&frame(input)?)? != json!({"Extract":{"index":0}}) {
        return Err("Unexpected PDF extraction request".into());
    }
    let text = json!({"Text":{"index":0,"text":format!("Document {name}")}});
    respond(output, &serde_json::to_vec(&text)?)
}

fn candle(root: &Path, input: &mut impl BufRead, output: &mut impl Write) -> Test {
    let mut line = String::new();
    input.read_line(&mut line)?;
    let model: Value = serde_json::from_str(&line)?;
    let path = model["model"].as_str().ok_or("missing model file")?;
    if Path::new(path).parent() != Some(root) {
        return Err("Wrong model directory".into());
    }
    writeln!(output, "{}", json!({"ready":true,"backend":"candle"}))?;
    output.flush()?;
    if root.file_name().is_some_and(|name| name == "stall") {
        // Let the client fill a real pipe and exercise cancellation during the write.
        input.read_exact(&mut [0])?;
        return wait_for_release(root);
    }
    let size = usize::try_from(model["dimension"].as_u64().ok_or("missing dimension")?)?;
    if !(1..=65536).contains(&size) {
        return Err("Invalid model dimension".into());
    }
    let mut vector = vec![0; size];
    vector[0] = 1;
    for request in input.lines() {
        let data: Value = serde_json::from_str(&request?)?;
        let n = data["texts"].as_array().ok_or("missing text batch")?.len();
        if size.saturating_mul(n) > LIMIT / 2 {
            return Err("Oversized fixture batch".into());
        }
        output.write_all(b"{\"vectors\":[")?;
        for i in 0..n {
            if i > 0 {
                output.write_all(b",")?;
            }
            serde_json::to_writer(&mut *output, &vector)?;
        }
        output.write_all(b"]}\n")?;
        output.flush()?;
    }
    Ok(())
}

fn formatted(data: &[u8]) -> Test {
    let mut archive = ZipArchive::new(Cursor::new(data))?;
    let mut xml = String::new();
    archive
        .by_name("content.xml")?
        .take((LIMIT + 1) as u64)
        .read_to_string(&mut xml)?;
    if xml.len() > LIMIT || !xml.contains("Paper") || xml.contains("[[cite:") {
        return Err("Expected formatted Paper manuscript".into());
    }
    Ok(())
}

fn stream(input: &mut impl Read, output: &mut impl Write) -> Test {
    formatted(&frame(input)?)?;
    let atlas = [1, 0, 100f32.to_bits(), 120f32.to_bits(), 0].map(u32::to_le_bytes);
    respond(output, atlas.as_flattened())?;
    if word(input)? & 0xFFFF != 0 {
        return Err("Expected first page".into());
    }
    let page = [1, 1, 1, 100f32.to_bits()].map(u32::to_le_bytes);
    output.write_all(page.as_flattened())?;
    output.write_all(b"test")?;
    output.flush()?;
    Ok(())
}

fn publish(root: &Path, input: &mut impl Read, output: &mut impl Write) -> Test {
    let mut bytes = vec![];
    input.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err("Oversized fixture manuscript".into());
    }
    formatted(&bytes)?;
    if root.join("replace").try_exists()? {
        fs::write(root.join("Paper.odt"), b"new revision")?;
    }
    output.write_all(b"%PDF-1.7\nPaper\n%%EOF")?;
    output.flush()?;
    Ok(())
}

fn main() -> Test {
    let executable = env::current_exe()?;
    let root = executable.parent().ok_or("missing fixture directory")?;
    let args: Vec<_> = env::args().skip(1).collect();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--pdf-render-worker"] => extract(root, &mut input, &mut output),
        ["--candle-worker"] => candle(root, &mut input, &mut output),
        ["--docx-page-worker", "stream"] => stream(&mut input, &mut output),
        ["--docx-page-worker", "pdf"] => publish(root, &mut input, &mut output),
        _ => Err("Unknown fixture worker request".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn document(content: &str) -> Test<Vec<u8>> {
        let mut file = ZipWriter::new(Cursor::new(Vec::new()));
        file.start_file("content.xml", SimpleFileOptions::default())?;
        file.write_all(content.as_bytes())?;
        Ok(file.finish()?.into_inner())
    }

    #[test]
    fn formatted_odt_required_and_page_frame_is_exact() -> Test {
        for bad in ["Other", "Paper [[cite:a]]"] {
            assert!(formatted(&document(bad)?).is_err());
        }
        let bytes = document("<p>Paper</p>")?;
        let mut request = u32::try_from(bytes.len())?.to_le_bytes().to_vec();
        request.extend(bytes);
        request.extend((1_u32 << 31).to_le_bytes());
        let mut response = vec![];
        stream(&mut request.as_slice(), &mut response)?;
        let mut expected = vec![];
        for n in [
            20,
            1,
            0,
            100f32.to_bits(),
            120f32.to_bits(),
            0,
            1,
            1,
            1,
            100f32.to_bits(),
        ] {
            expected.extend(n.to_le_bytes());
        }
        expected.extend(b"test");
        assert_eq!(response, expected);
        assert!(stream(&mut &request[..request.len() - 1], &mut vec![]).is_err());
        Ok(())
    }

    #[test]
    fn preserve_model_identity_and_batch_shape() -> Test {
        let root = Path::new("/fixture/model");
        let request =
            b"{\"model\":\"/fixture/model/a\",\"dimension\":3}\n{\"texts\":[\"one\",\"two\"]}\n";
        let mut response = vec![];
        candle(root, &mut request.as_slice(), &mut response)?;
        let replies = String::from_utf8(response)?;
        let mut lines = replies.lines();
        assert_eq!(
            serde_json::from_str::<Value>(lines.next().ok_or("missing ready")?)?,
            json!({"ready":true,"backend":"candle"})
        );
        assert_eq!(
            serde_json::from_str::<Value>(lines.next().ok_or("missing vectors")?)?,
            json!({"vectors":[[1,0,0],[1,0,0]]})
        );
        assert!(lines.next().is_none());
        assert!(candle(Path::new("/other"), &mut request.as_slice(), &mut vec![]).is_err());
        Ok(())
    }

    #[test]
    fn reject_missing_or_large_wire_frames() {
        assert!(frame(&mut 0_u32.to_le_bytes().as_slice()).is_err());
        assert!(frame(&mut u32::MAX.to_le_bytes().as_slice()).is_err());
        assert!(frame(&mut 2_u32.to_le_bytes().as_slice()).is_err());
    }
}
