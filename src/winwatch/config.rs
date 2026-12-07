use std::hash::Hash;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::winwatch::{WindowInfo, WindowState};

#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleScope {
    Focused,
    Opened,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WatcherAction {
    Pause,
    Resume,
}

/// A rule for the window watcher system.
///
/// Rules are how the window watcher tracks opened blacklist windows/applications.
/// Each rule has a scope, to checker whether the app is just opened, or focused (opened matches on focus as well).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    #[serde(with = "serde_regex", default)]
    app_id: Option<Regex>,
    #[serde(with = "serde_regex", default)]
    title: Option<Regex>,
    active_policy: RuleScope,
}

impl PartialEq for Rule {
    fn eq(&self, other: &Self) -> bool {
        self.app_id.as_ref().map(Regex::as_str) == other.app_id.as_ref().map(Regex::as_str)
            && self.title.as_ref().map(Regex::as_str) == other.title.as_ref().map(Regex::as_str)
            && self.active_policy == other.active_policy
    }
}

impl Eq for Rule {}

impl Rule {
    pub fn new(
        app_id: impl Into<Option<Regex>>,
        title: impl Into<Option<Regex>>,
        active_policy: RuleScope,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            title: title.into(),
            active_policy,
        }
    }

    /// A rule that watches windows whose app id matches `pattern`.
    fn matching_app_id(pattern: &str, active_policy: RuleScope) -> Self {
        Self {
            app_id: Some(Regex::new(pattern).unwrap()),
            title: None,
            active_policy,
        }
    }

    /// A rule that watches windows whose title matches `pattern`.
    fn matching_title(pattern: &str, active_policy: RuleScope) -> Self {
        Self {
            app_id: None,
            title: Some(Regex::new(pattern).unwrap()),
            active_policy,
        }
    }

    fn match_identity(&self, window: &WindowInfo) -> bool {
        let app_id_matches = self
            .app_id
            .as_ref()
            .zip(window.app_id.as_ref())
            .is_some_and(|(regex, app_id)| regex.is_match(app_id));
        let title_matches = self
            .title
            .as_ref()
            .zip(window.title.as_ref())
            .is_some_and(|(regex, title)| regex.is_match(title));
        app_id_matches || title_matches
    }

    /// Check whether the rule's [`scope`] matches the given window.
    ///
    /// [`scope`]: RuleScope
    fn in_scope(&self, window_state: &WindowState) -> bool {
        match self.active_policy {
            RuleScope::Focused => window_state
                .focused_window()
                .is_some_and(|window| self.match_identity(&window)),
            RuleScope::Opened => window_state
                .windows
                .values()
                .any(|window| self.match_identity(window)),
        }
    }
}

/// A set of rules to match against windows.
///
/// The rule set contains a set of [`Rule`]s which it uses to decide whether to pause, resume,
/// or do nothing when a window event happens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSet {
    rules: Vec<Rule>,
}

impl RuleSet {
    pub fn with_rules(rules: Vec<Rule>) -> Self {
        Self { rules }
    }

    pub(super) fn action(&self, window_state: &super::WindowState) -> WatcherAction {
        let in_scope = self.rules.iter().any(|rule| rule.in_scope(window_state));
        if in_scope {
            WatcherAction::Pause
        } else {
            WatcherAction::Resume
        }
    }
}

/// The app the mock settings watch while it holds the focus.
pub const MOCK_FOCUSED_APP_ID: &str = "dev.zed.Zed";
/// The app the mock settings stay paused for while any of its windows is open.
pub const MOCK_OPENED_APP_ID: &str = "com.mitchellh.ghostty";
/// The window title the mock settings watch while it holds the focus.
pub const MOCK_TITLE: &str = "Meeting";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowWatcherSettings {
    pub enabled: bool,
    #[serde(flatten)]
    pub rule_set: RuleSet,
}

impl WindowWatcherSettings {
    pub fn mock_settings() -> Self {
        let rules = vec![
            Rule::new(
                Regex::new(MOCK_FOCUSED_APP_ID).unwrap(),
                None,
                RuleScope::Focused,
            ),
            Rule::new(
                Regex::new(MOCK_OPENED_APP_ID).unwrap(),
                None,
                RuleScope::Opened,
            ),
            Rule::new(None, Regex::new(MOCK_TITLE).unwrap(), RuleScope::Opened),
        ];
        let rule_set = RuleSet::with_rules(rules);
        Self {
            enabled: true,
            rule_set,
        }
    }
}
