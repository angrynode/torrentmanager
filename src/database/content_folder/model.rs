use camino::{Utf8Path, Utf8PathBuf};

use crate::database::torrent::Torrent;
use crate::helpers::normalized_path::NormalizedPathComponent;

/// A content folder to store associated files.
///
/// Each content folder has a name and an associated path on disk, a Category
/// and it can have an Parent Content Folder (None if it's the first folder
/// in category)
#[derive(Debug, Clone, toasty::Model)]
pub struct ContentFolder {
    #[key]
    #[auto]
    pub id: u64,
    #[index]
    pub parent_id: Option<u64>,
    #[column(type = json)]
    pub name: toasty::Json<NormalizedPathComponent>,
    #[belongs_to(key = parent_id, references = id)]
    parent: toasty::Deferred<Option<Self>>,
    #[has_many]
    pub torrents: toasty::Deferred<Vec<Torrent>>,
}

impl ContentFolder {
    #[allow(dead_code)]
    pub fn siblings_from_list<'a>(&self, list: &'a [Self]) -> Vec<&'a Self> {
        list.iter()
            .filter(|x| self.parent_id == x.parent_id)
            .collect()
    }

    pub fn ancestors_from_list<'a>(&self, list: &'a [Self]) -> Vec<&'a Self> {
        // At first we traverse the filetree from the bottom up we'll reverse it later.
        let mut ancestors = vec![];

        let mut parent_id = self.parent_id;
        while let Some(id) = parent_id {
            // Here we assume the parent cannot have been deleted without the relation being deleted too
            // Otherwise, it will crash!
            let parent = list.iter().find(|x| x.id == id).unwrap();
            parent_id = parent.parent_id;
            ancestors.push(parent);
        }

        ancestors.into_iter().rev().collect()
    }

    pub fn children_from_list<'a>(&self, list: &'a [Self]) -> Vec<&'a Self> {
        list.iter()
            .filter(|x| x.parent_id == Some(self.id))
            .collect()
    }

    pub fn path_from_list(&self, basedir: &Utf8Path, list: &[Self]) -> Utf8PathBuf {
        let mut path = basedir.to_path_buf();
        for folder in self.ancestors_from_list(list) {
            path.push(folder.name.as_str());
        }
        path.push(self.name.as_str());
        path
    }
}
