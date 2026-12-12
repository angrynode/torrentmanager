use askama::Template;

#[derive(Template, Clone, Debug)]
#[template(path = "shared/alert.html")]
pub struct Alert {
    pub title: String,
    pub variant: String,
    pub actions: Vec<Actions>,
}

#[derive(Clone, Debug)]
pub enum Actions {
    None,
    Button {
        url: String,
        icon: String,
        color: String,
        tooltip: Option<String>,
    },
}
