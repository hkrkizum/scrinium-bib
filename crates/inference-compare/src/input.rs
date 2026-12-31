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
