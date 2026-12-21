use super::*;
#[derive(Clone, Copy, Debug)]
pub(super) enum WebAction {
    Open,
    Copy,
    Stop,
}

pub(super) fn web_access(port: &mut Port, action: WebAction) -> Result<(), String> {
    let access = port
        .0
        .web_access()
        .ok_or("Web access requires the native host")?;
    match action {
        WebAction::Stop => access.stop(),
        WebAction::Copy => input::copy(access.link()?),
        WebAction::Open => {
            let link = access.link()?;
            open::that(link).map_err(|e| format!("Could not open the web client: {e}"))?;
        }
    }
    Ok(())
}
