//! The setup assistant: shown the first time brasa opens on a machine that is not set up yet (a
//! package install, say). Each step is an existing `tm` command, so the window and `make setup` do
//! the same thing. This file holds what it decides; app.rs draws it.

use crate::i18n::Texts;

/// One `tm` command of the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Conf,
    Plugins,
    Link,
    Boot,
}

impl Step {
    pub fn args(self) -> Vec<String> {
        let command = match self {
            Step::Conf => "conf",
            Step::Plugins => "plugins",
            Step::Link => "link",
            Step::Boot => "boot",
        };
        vec![command.to_string()]
    }

    pub fn label(self, t: &Texts) -> &'static str {
        match self {
            Step::Conf => t.step_conf,
            Step::Plugins => t.step_plugins,
            Step::Link => t.step_link,
            Step::Boot => t.step_boot,
        }
    }
}

/// The assistant's pages: welcome (and language), what to set up, the steps running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Welcome,
    Choose,
    Run,
}

/// The assistant while it is open.
#[derive(Debug)]
pub struct Assistant {
    pub page: Page,
    pub choices: Choices,
    pub progress: Progress,
    /// A step is running on its thread (the real window); its result comes back on a channel.
    pub running: bool,
}

impl Default for Assistant {
    fn default() -> Self {
        Assistant {
            page: Page::Welcome,
            choices: Choices::default(),
            progress: Progress::default(),
            running: false,
        }
    }
}

/// What the person picked on the second page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    /// brasa's tmux.conf and the plugins it loads (saving every 15 minutes).
    pub settings: bool,
    /// `tm` in ~/.local/bin, with its completions.
    pub command: bool,
    /// tmux started at login, restoring the last save. Needs the settings (the plugins).
    pub boot: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            settings: true,
            command: true,
            boot: true,
        }
    }
}

impl Choices {
    /// The steps to run, in the order `tm setup` runs them.
    pub fn plan(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.settings {
            steps.extend([Step::Conf, Step::Plugins]);
        }
        if self.command {
            steps.push(Step::Link);
        }
        if self.settings && self.boot {
            steps.push(Step::Boot);
        }
        steps
    }
}

/// The steps being run and how each went. One runs at a time; the first failure stops the rest.
#[derive(Debug, Default)]
pub struct Progress {
    steps: Vec<Step>,
    results: Vec<Option<Result<(), String>>>,
}

impl Progress {
    pub fn new(steps: Vec<Step>) -> Self {
        let results = vec![None; steps.len()];
        Progress { steps, results }
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The result of STEP, once it ran.
    pub fn result(&self, i: usize) -> Option<&Result<(), String>> {
        self.results.get(i)?.as_ref()
    }

    /// The next step to run: none while a step failed, or when all are done.
    pub fn next(&self) -> Option<(usize, Step)> {
        if self.failure().is_some() {
            return None;
        }
        let i = self.results.iter().position(Option::is_none)?;
        Some((i, self.steps[i]))
    }

    pub fn record(&mut self, i: usize, result: Result<(), String>) {
        if let Some(slot) = self.results.get_mut(i) {
            *slot = Some(result);
        }
    }

    /// The step that failed and its error.
    pub fn failure(&self) -> Option<(Step, &str)> {
        self.results
            .iter()
            .zip(&self.steps)
            .find_map(|(r, s)| match r {
                Some(Err(e)) => Some((*s, e.as_str())),
                _ => None,
            })
    }

    pub fn done(&self) -> bool {
        self.results.iter().all(|r| matches!(r, Some(Ok(()))))
    }

    /// Forget the failure, so the failed step runs again (the ones before it are kept).
    pub fn retry(&mut self) {
        for r in &mut self.results {
            if matches!(r, Some(Err(_))) {
                *r = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_is_a_tm_command() {
        let args: Vec<_> = [Step::Conf, Step::Plugins, Step::Link, Step::Boot]
            .into_iter()
            .map(Step::args)
            .collect();
        assert_eq!(args, [["conf"], ["plugins"], ["link"], ["boot"]]);
    }

    #[test]
    fn the_plan_follows_tm_setup_and_boot_needs_the_settings() {
        use Step::*;
        assert_eq!(Choices::default().plan(), [Conf, Plugins, Link, Boot]);
        let c = |settings, command, boot| {
            Choices {
                settings,
                command,
                boot,
            }
            .plan()
        };
        assert_eq!(c(true, false, true), [Conf, Plugins, Boot]);
        assert_eq!(c(false, true, true), [Link]);
        assert_eq!(c(true, true, false), [Conf, Plugins, Link]);
        assert!(c(false, false, true).is_empty());
    }

    #[test]
    fn progress_runs_in_order_and_stops_at_a_failure() {
        use Step::*;
        let mut p = Progress::new(vec![Conf, Plugins, Boot]);
        assert_eq!(p.next(), Some((0, Conf)));
        p.record(0, Ok(()));
        assert_eq!(p.next(), Some((1, Plugins)));
        p.record(1, Err("Could not clone TPM.".into()));
        assert_eq!(p.next(), None);
        assert_eq!(p.failure(), Some((Plugins, "Could not clone TPM.")));
        assert!(!p.done());
        p.retry();
        assert_eq!(p.failure(), None);
        assert_eq!(p.result(0), Some(&Ok(())));
        assert_eq!(p.next(), Some((1, Plugins)));
        p.record(1, Ok(()));
        p.record(2, Ok(()));
        assert_eq!(p.next(), None);
        assert!(p.done());
    }

    #[test]
    fn nothing_to_run_is_done_at_once() {
        assert!(Progress::new(Vec::new()).done());
    }
}
