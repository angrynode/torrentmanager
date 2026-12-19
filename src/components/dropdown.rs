use askama::Template;

use crate::database::content_folder::ContentFolder;

pub enum DropDownAction {
    CreateSubfolder { parent_id: Option<u64> },
    ImportMagnetLink { parent_name: String, parent_id: u64 },
    ImportTorrentFile { parent_name: String, parent_id: u64 },
}

#[derive(Template)]
#[template(path = "components/dropdown.html")]
pub struct DropDown {
    pub actions: Vec<DropDownAction>,
}

impl DropDown {
    pub fn from_opt_folder(folder: Option<&ContentFolder>) -> Self {
        if let Some(folder) = folder {
            Self::from_content_folder(folder)
        } else {
            Self::from_index()
        }
    }

    pub fn from_content_folder(folder: &ContentFolder) -> Self {
        Self {
            actions: vec![
                DropDownAction::CreateSubfolder {
                    parent_id: Some(folder.id),
                },
                DropDownAction::ImportMagnetLink {
                    parent_name: folder.name.to_string(),
                    parent_id: folder.id,
                },
                DropDownAction::ImportTorrentFile {
                    parent_name: folder.name.to_string(),
                    parent_id: folder.id,
                },
            ],
        }
    }

    pub fn from_index() -> Self {
        Self {
            actions: vec![DropDownAction::CreateSubfolder { parent_id: None }],
        }
    }
}
