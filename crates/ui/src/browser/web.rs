//! Browser overlays use the same pane rectangles as the native plugin. The DOM
//! owns focus inside each overlay. Workspace edits still go through Client.
use super::*;
use wasm_bindgen::prelude::*;

pub(super) struct BrowserPlugin;
impl Plugin for BrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, events.after(receive).before(input::keys))
            .add_systems(PreUpdate, layout.after(draw::layout).before(focus));
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = Cormac, js_name = browserLayout)]
    fn place(layout: &str);
    #[wasm_bindgen(js_namespace = Cormac, js_name = browserTheme)]
    fn apply_theme(colors: &str);
    #[wasm_bindgen(js_namespace = Cormac, js_name = browserEvent)]
    fn next() -> Option<String>;
    #[wasm_bindgen(js_namespace = Cormac, js_name = browserMotion)]
    fn motion(id: &str, action: &str);
    #[wasm_bindgen(js_namespace = Cormac, js_name = browserAddress)]
    fn address(id: &str, url: &str, error: &str) -> bool;
}

#[derive(serde::Deserialize)]
struct Event {
    id: String,
    kind: String,
    value: String,
}

fn events(mut v: ResMut<View>, mut port: ResMut<Port>) {
    while let Some(text) = next() {
        let Ok(Event { id, kind, value }) = serde_json::from_str(&text) else {
            continue;
        };
        let Ok(pane) = id.parse() else { continue };
        if !matches!(
            v.state
                .workspace
                .pane(pane)
                .and_then(|p| p.content.as_ref()),
            Some(PaneContent::Browser(_))
        ) {
            continue;
        }
        match kind.as_str() {
            "activate" if v.overlay.is_none() && v.active() != pane => {
                v.select(pane);
                let project = v.project;
                v.request(&mut port, Command::Remember(project, pane));
            }
            "vim" if pane == v.active() && v.overlay.is_none() => vim::toggle(&mut v),
            "address" => {
                let result = cormac_core::browser_address(&value).and_then(|url| {
                    cormac_core::web_address(url.as_str())
                        .ok_or("Enter an HTTP or HTTPS address. Serve local files using a development server.")
                });
                match result {
                    Ok(url) => {
                        if !address(&id, url.as_str(), "") {
                            continue;
                        }
                        v.request(
                            &mut port,
                            Command::Navigate(pane, PaneContent::Browser(url.into())),
                        );
                    }
                    Err(e) => {
                        address(&id, "", e);
                    }
                }
            }
            "title" => {
                let title: String = value
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(160)
                    .collect();
                if title.is_empty() {
                    v.page_titles.remove(&pane);
                } else {
                    v.page_titles.insert(pane, title);
                }
                v.dirty = true;
            }
            _ => {}
        }
    }
}

#[derive(serde::Serialize, PartialEq)]
struct BrowserPane<'a> {
    id: String,
    url: &'a str,
    profile: Option<&'a str>,
    bounds: Option<[f32; 4]>,
    active: bool,
    light: bool,
    vim: bool,
    normal: bool,
}

pub(super) fn navigate(id: Id, command: vim::Motion, _count: usize) {
    use vim::Motion::*;
    let action = match command {
        Back => "back",
        Forward => "forward",
        Open => "address",
        Reload => "reload",
        _ => return,
    };
    motion(&id.to_string(), action);
}
fn layout(
    v: Res<View>,
    theme: Res<Theme>,
    palette: Res<design::ThemeOverrides>,
    mut previous: Local<String>,
) {
    // DOM controls sit above the canvas. Resolve their CSS colors from the
    // same resources as Bevy nodes, including imported Cormac themes.
    if theme.is_changed() || palette.is_changed() {
        let colors = [
            ("bar", Tok::Panel),
            ("bg", Tok::Editor),
            ("fg", Tok::Text),
            ("muted", Tok::Text2),
            ("line", Tok::Hairline),
            ("accent", Tok::AccentFg),
            ("selected", Tok::SegmentOn),
            ("success", Tok::Success),
            ("field", Tok::Field),
            ("hover", Tok::FieldHover),
            ("pressed", Tok::FieldPressed),
        ]
        .map(|(key, token)| (key, palette.resolve(&theme, token).to_srgba().to_hex()));
        apply_theme(&serde_json::to_string(&colors).unwrap());
    }
    if !v.is_changed() {
        return;
    }
    let ws = &v.state.workspace;
    let panes: Vec<_> = ws
        .projects
        .iter()
        .flat_map(|p| p.panes())
        .filter_map(|p| {
            let Some(PaneContent::Browser(url)) = &p.content else {
                return None;
            };
            let bounds = v
                .positions
                .get(&p.id)
                .filter(|r| {
                    v.overlay.is_none() && v.drag.is_none() && r.width() > 80. && r.height() > 52.
                })
                .map(|r| [r.min.x, r.min.y, r.width(), r.height()]);
            Some(BrowserPane {
                id: p.id.to_string(),
                profile: p.browser_profile.as_deref(),
                url,
                bounds,
                active: p.id == v.active(),
                light: ws.settings.light,
                vim: ws.settings.preferences.vim,
                normal: p.id == v.active() && vim::active(&v),
            })
        })
        .collect();
    let data = serde_json::to_string(&panes).unwrap();
    if data != *previous {
        place(&data);
        *previous = data;
    }
}
