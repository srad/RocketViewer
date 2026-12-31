use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    NextImage,
    PrevImage,
    FirstImage,
    LastImage,
    OpenPath(PathBuf),
    PasteClipboard,
    DeleteCurrent,
    CloseWindow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsavedDecision {
    OverwriteOriginal,
    SaveCopy(PathBuf),
    DiscardChanges,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardOutcome {
    ProceedImmediately(PendingAction),
    PromptUser(PendingAction),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardResolution {
    OverwriteThenExecute(PendingAction),
    SaveCopyThenExecute {
        target_path: PathBuf,
        next: PendingAction,
    },
    DiscardThenExecute(PendingAction),
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NavigationGuard {
    pending: Option<PendingAction>,
}

impl NavigationGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_prompt_open(&self) -> bool {
        self.pending.is_some()
    }

    pub fn pending_action(&self) -> Option<&PendingAction> {
        self.pending.as_ref()
    }

    pub fn reopen(&mut self, action: PendingAction) {
        self.pending = Some(action);
    }

    pub fn intercept(&mut self, action: PendingAction, is_dirty: bool) -> GuardOutcome {
        if is_dirty {
            self.pending = Some(action.clone());
            GuardOutcome::PromptUser(action)
        } else {
            self.pending = None;
            GuardOutcome::ProceedImmediately(action)
        }
    }

    pub fn resolve(&mut self, decision: UnsavedDecision) -> Option<GuardResolution> {
        let pending = self.pending.take()?;
        let resolution = match decision {
            UnsavedDecision::OverwriteOriginal => GuardResolution::OverwriteThenExecute(pending),
            UnsavedDecision::SaveCopy(target_path) => GuardResolution::SaveCopyThenExecute {
                target_path,
                next: pending,
            },
            UnsavedDecision::DiscardChanges => GuardResolution::DiscardThenExecute(pending),
            UnsavedDecision::Cancel => GuardResolution::Cancelled,
        };
        Some(resolution)
    }
}
