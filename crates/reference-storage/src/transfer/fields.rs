//! Present and validate field choices against the verified local match.
use super::plan::{CONFLICT, PreviewRow};
use crate::{
    Result,
    reconcile::{Choice, Effect, Projection, Selection, project},
};
use reference_domain::Bibliography;

impl PreviewRow {
    fn project(&self, selected: Option<&Selection>) -> Option<Projection> {
        if !self.verified {
            return None;
        }
        let current = &self.existing.as_ref()?.bibliography;
        Some(project(current, &self.record.work, selected))
    }

    /// Options depend on whether the incoming author list has been chosen.
    pub fn changes(&self, selected: &Selection) -> Vec<Choice> {
        self.project(Some(selected))
            .map(|p| p.choices)
            .unwrap_or_default()
    }

    /// Propose non-destructive additions only, without committing anything.
    pub fn fill_blanks(&self) -> Selection {
        self.project(None)
            .into_iter()
            .flat_map(|p| p.choices)
            .filter(|choice| choice.effect == Effect::Fill)
            .map(|choice| choice.field)
            .collect()
    }

    /// Resolve the exact result, rejecting empty, unsupported or stale choices.
    pub fn reconciled(&self, selected: &Selection) -> Result<Bibliography> {
        let projected = self.project(Some(selected)).ok_or(CONFLICT)?;
        if selected.is_empty()
            || projected
                .choices
                .iter()
                .filter(|choice| selected.contains(&choice.field))
                .count()
                != selected.len()
        {
            return Err(CONFLICT);
        }
        Ok(projected.result)
    }
}
