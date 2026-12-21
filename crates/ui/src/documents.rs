use super::*;

impl View {
    fn beside(&self, id: Id) -> Option<(Id, Option<Id>)> {
        let p = self.state.workspace.parent(id)?;
        Some((p.id, p.card(id).map(|c| c.id)))
    }
    pub(super) fn open_file(&mut self, port: &mut Port, id: Id, path: String, is_image: bool) {
        let Some((project, after)) = self.beside(id) else {
            return;
        };
        if let Some(content) = document(&path, is_image) {
            self.edit(
                port,
                Edit::Open {
                    project,
                    after,
                    content,
                },
            );
            return;
        }
        #[cfg(target_os = "macos")]
        {
            use objc2_app_kit::NSWorkspace;
            use objc2_foundation::{NSString, NSURL};
            let file = NSURL::fileURLWithPath(&NSString::from_str(&path));
            if !NSWorkspace::sharedWorkspace().openURL(&file) {
                self.error("macOS could not open this file.".into())
            }
        }
        #[cfg(any(windows, target_os = "linux"))]
        if let Err(e) = open::that(&path) {
            self.error(format!("Could not open file: {e}"));
        }
        #[cfg(target_arch = "wasm32")]
        self.error("Open this file in the native app.".into());
    }
    // Space browses a folder without accumulating one card per image. Return
    // always opens a separate card so two images can be compared side by side.
    pub(super) fn preview_beside(&mut self, port: &mut Port, id: Id, path: &str) {
        let neighbor = self.current().and_then(|p| {
            let at = p.cards.iter().position(|c| c.tree.contains(id))?;
            let next = p.cards.get(at + 1)?;
            next.tree.leaves().into_iter().find_map(|p| {
                if let Some(PaneContent::Image(old)) = &p.content
                    && (old.is_empty()
                        || std::path::Path::new(old).parent()
                            == std::path::Path::new(path).parent())
                {
                    Some(p.id)
                } else {
                    None
                }
            })
        });
        if let Some(image) = neighbor {
            self.show_document(port, image, PaneContent::Image(path.to_owned()));
        } else {
            self.open_file(port, id, path.to_owned(), true);
        }
    }

    pub(super) fn terminal_here(&mut self, port: &mut Port, id: Id, cwd: String) {
        if let Some((project, after)) = self.beside(id) {
            self.edit(
                port,
                Edit::TerminalAt {
                    project,
                    after,
                    cwd,
                },
            );
        }
    }

    pub(super) fn show_document(&mut self, port: &mut Port, id: Id, content: PaneContent) {
        if let Some(old) = self
            .state
            .workspace
            .pane(id)
            .and_then(|p| p.content.as_ref())
            && std::mem::discriminant(old) == std::mem::discriminant(&content)
        {
            self.select(id);
            self.request(port, Command::Remember(self.project, id));
            self.request(port, Command::Navigate(id, content));
        } else {
            self.edit(
                port,
                Edit::Open {
                    project: self.project,
                    after: self.current().and_then(|p| p.card(id)).map(|c| c.id),
                    content,
                },
            );
        }
    }
}

fn document(path: &str, is_image: bool) -> Option<PaneContent> {
    if is_image {
        return Some(PaneContent::Image(path.to_owned()));
    }
    #[cfg(all(target_os = "macos", not(feature = "portable")))]
    if path
        .rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "html" | "htm"))
        && let Ok(url) = url::Url::from_file_path(path)
    {
        return Some(PaneContent::Browser(url.into()));
    }
    None
}

// A Finder drop only previews a document. Never launch an external application from it.
pub(super) fn drops(
    mut events: MessageReader<bevy::window::FileDragAndDrop>,
    window: Single<&Window>,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
) {
    let Some(path) = events.read().find_map(|e| match e {
        bevy::window::FileDragAndDrop::DroppedFile { path_buf, .. } => Some(path_buf.clone()),
        _ => None,
    }) else {
        return;
    };
    events.clear();
    if v.overlay.is_some() || v.quick {
        return;
    }
    let Some(s) = path.to_str() else {
        v.error("Unsupported filename".into());
        return;
    };
    let content = if path.is_dir() {
        PaneContent::Files(s.to_owned())
    } else if let Some(doc) = document(s, cormac_core::is_image_path(s)) {
        doc
    } else {
        v.error("Drop a folder, image or HTML document to preview it.".into());
        return;
    };
    let id = window
        .cursor_position()
        .and_then(|pos| {
            v.positions
                .iter()
                .find(|(_, r)| r.contains(pos))
                .map(|(id, _)| *id)
        })
        .unwrap_or(v.pane);
    v.show_document(&mut port, id, content)
}
