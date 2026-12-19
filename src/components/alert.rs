use askama::Template;

use crate::components::theme::BootstrapVariant;

/// An reusable Alert
#[derive(Template, Clone, Debug)]
#[template(path = "components/alert.html")]
pub struct Alert {
    /// Strong element in front of title
    pub strong: Option<String>,
    /// title of the alert
    pub title: String,
    /// Bootstrap Variant
    pub variant: BootstrapVariant,
    /// icon in front of title. ex: fa-folder
    pub icon: Option<String>,
    /// List of possible actions in the right side of alert
    pub actions: Vec<Actions>,
}

impl Default for Alert {
    fn default() -> Self {
        Self {
            strong: None,
            title: "".to_string(),
            variant: BootstrapVariant::Info,
            icon: None,
            actions: vec![],
        }
    }
}

/// The right side of Alert. Can add another actions type in futur
#[derive(Clone, Debug)]
pub enum Actions {
    None,
    Button(AlertButton),
}

// Button element in Actions
#[derive(Debug, Clone)]
pub struct AlertButton {
    pub url: String,
    pub icon: String,
    pub color: BootstrapVariant,
    /// Bootstrap tooltip element. None for no tooltip
    pub tooltip: Option<String>,
    /// if false, display button in a link
    pub has_form: bool,
    /// Useless without has_form set to true
    pub form_id: Option<String>,
}

impl Default for AlertButton {
    fn default() -> Self {
        Self {
            url: "".to_string(),
            icon: "".to_string(),
            color: BootstrapVariant::Info,
            tooltip: None,
            has_form: false,
            form_id: None,
        }
    }
}
