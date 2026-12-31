//! Shared shape, padding and pooling contract.
pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub(super) type Forward = Box<dyn FnMut(&Input) -> Result<Vec<f32>>>;
pub(super) struct Input {
    pub(super) ids: Vec<i32>,
    pub(super) mask: Vec<i32>,
    pub(super) n: usize,
    pub(super) width: usize,
}
impl Input {
    pub(super) fn new(rows: &[&[u32]]) -> Result<Self> {
        let n = rows.len();
        let width = rows.iter().map(|r| r.len()).max().ok_or("Empty batch")?;
        if n > 64 || width > 512 || rows.iter().any(|r| r.is_empty()) {
            return Err("Invalid input".into());
        }
        let mut ids = vec![1; n * width];
        let mut mask = vec![0; n * width];
        for (i, row) in rows.iter().enumerate() {
            for (j, id) in row.iter().enumerate() {
                ids[i * width + j] = i32::try_from(*id)?;
                mask[i * width + j] = 1;
            }
        }
        Ok(Self {
            ids,
            mask,
            n,
            width,
        })
    }
    // Only split before dispatch. Unexpected allocation failures or device
    // loss terminate the probe and must never be reported as successful rows.
    #[cfg(any(test, feature = "gpu"))]
    pub(super) fn bounded(
        &self,
        bytes: usize,
        run: &mut impl FnMut(&Input) -> Result<Vec<f32>>,
    ) -> Result<Vec<f32>> {
        if limits(true, bytes, self.n, self.width).is_ok() {
            return run(self);
        }
        if self.n <= 1 {
            return Err("Insufficient GPU buffer".into());
        }
        let middle = self.n / 2;
        let mut result = Vec::new();
        for range in [0..middle, middle..self.n] {
            let rows = range.len();
            let span = range.start * self.width..range.end * self.width;
            let part = Self {
                ids: self.ids[span.clone()].to_vec(),
                mask: self.mask[span].to_vec(),
                n: rows,
                width: self.width,
            };
            result.extend(part.bounded(bytes, run)?);
        }
        Ok(result)
    }

    pub(super) fn pool(&self, hidden: &[f32]) -> Result<Vec<Vec<f32>>> {
        if self.ids.len() != self.n * self.width || hidden.len() != self.n * self.width * 384 {
            return Err("Invalid shape".into());
        }
        let mut out = vec![vec![0f32; 384]; self.n];
        for (i, (row, &flag)) in hidden
            .as_chunks::<384>()
            .0
            .iter()
            .zip(&self.mask)
            .enumerate()
        {
            if flag == 1 {
                for (x, y) in out[i / self.width].iter_mut().zip(row) {
                    *x += y;
                }
            }
        }
        for (row, mask) in out.iter_mut().zip(self.mask.chunks_exact(self.width)) {
            let count = mask.iter().sum::<i32>() as f32;
            for x in &mut *row {
                *x /= count;
            }
            let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt();
            if !norm.is_finite() || norm <= 0. {
                return Err("Invalid output".into());
            }
            for x in row {
                *x /= norm;
            }
        }
        Ok(out)
    }
}

// The largest single table sent to the device is a projection matrix.
// Restrict the two largest activations as well. This is a per-binding
// ceiling, not a claim about available VRAM across all allocations.
#[cfg(any(test, feature = "gpu"))]
pub(super) fn limits(
    hardware: bool,
    bytes: usize,
    n: usize,
    width: usize,
) -> std::result::Result<(), &'static str> {
    if !hardware {
        return Err("Physical GPU required");
    }
    if !(1..=64).contains(&n)
        || !(1..=512).contains(&width)
        || n * width > 2048
        || n * width * width > 1_048_576
    {
        return Err("Reduce GPU batch");
    }
    if (384 * 1536)
        .max(n * width * 1536)
        .max(n * width * width * 12)
        * 4
        > bytes
    {
        return Err("Binding exceeds GPU buffer limit");
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_gpu_batch_splits_without_reordering() -> Result<()> {
        let ids = (1..=5).map(|i| vec![i; 512]).collect::<Vec<_>>();
        let input = Input::new(&ids.iter().map(Vec::as_slice).collect::<Vec<_>>())?;
        let mut sizes = Vec::new();
        let mut run = |b: &Input| {
            sizes.push(b.n);
            Ok(b.ids
                .chunks(b.width)
                .map(|row| row[0] as f32)
                .collect::<Vec<_>>())
        };
        assert_eq!(
            input.bounded(128 << 20, &mut run)?,
            vec![1., 2., 3., 4., 5.]
        );
        assert_eq!(sizes, vec![2, 3]);
        let mut lost = |_: &Input| Err("Device lost".into());
        assert!(input.bounded(128 << 20, &mut lost).is_err());
        Ok(())
    }

    #[test]
    fn gpu_limits_refuse_fallback_and_excessive_buffers() {
        assert!(limits(false, 128 << 20, 4, 512).is_err());
        assert!(limits(true, 1 << 20, 1, 512).is_err());
        assert!(limits(true, 128 << 20, 4, 512).is_ok());
        assert!(limits(true, 128 << 20, 5, 512).is_err());
        assert!(limits(true, 128 << 20, 16, 128).is_ok());
        assert!(limits(true, 128 << 20, 17, 128).is_err());
        assert!(limits(true, 128 << 20, 0, 128).is_err());
    }
}
