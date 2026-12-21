//! Native-only pairing and approval. No invite or management actions enter
//! the shared snapshot, web UI or browser command palette.
use super::*;
use cormac_core::{DeviceAction as D, PairingDecision as Decision};
use qrcode::{Color as Module, QrCode};

fn qr(value: &str) -> Option<Image> {
    let code = QrCode::new(value.as_bytes()).ok()?;
    let n = code.width() + 8;
    let mut rgba = vec![255; n * n * 4];
    for y in 0..code.width() {
        for x in 0..code.width() {
            if code[(x, y)] == Module::Dark {
                let i = ((y + 4) * n + x + 4) * 4;
                rgba[i..i + 3].fill(0);
            }
        }
    }
    let mut image = images::texture(n as u32, n as u32, rgba);
    image.sampler = bevy::image::ImageSampler::nearest();
    Some(image)
}

pub(crate) fn sync(
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut assets: ResMut<Assets<Image>>,
    time: Res<Time>,
    mut poll: Local<f32>,
    mut visible: Local<bool>,
) {
    let Some(access) = port.0.web_access() else {
        return;
    };
    if !matches!(v.overlay, Some(RemoteDevices)) {
        if *visible {
            if v.devices.invite.is_some() || v.devices.pending.is_some() {
                let _ = access.device_action(D::Cancel);
            }
            *visible = false;
            v.qr = None;
            v.devices = default();
        }
        return;
    }
    if *visible && !v.dirty && (!v.devices.enabled || time.elapsed_secs() < *poll) {
        return;
    }
    *visible = true;
    *poll = time.elapsed_secs() + 0.25;
    let devices = access.devices();
    if v.devices.invite != devices.invite {
        v.qr = devices
            .invite
            .as_deref()
            .and_then(qr)
            .map(|image| assets.add(image));
    }
    if devices != v.devices {
        v.devices = devices;
        v.dirty = true;
    }
}

pub(super) fn draw(c: &mut Canvas, v: &mut View) {
    let d = &v.devices;
    let w = (v.size.x - 32.).min(650.);
    let h = (v.size.y - 44.).min(422.);
    let x = ((v.size.x - w) / 2.).floor();
    let y = ((v.size.y - h) / 2.).floor();
    let left = x + 24.;
    let right = x + w - 24.;
    let bottom = y + h - 22.;
    let panel = rect(x, y, w, h);
    c.surface(panel, Tok::Panel, 16.);
    c.hits.push((panel, Ignore));
    c.z = 10;
    c.label(
        rect(left, y + 12., 240., 34.),
        "Remote Devices",
        Tok::Text,
        19.,
        true,
    );
    c.button(rect(right - 44., y + 15., 44., 26.), "Esc", Dismiss, false);
    let status = if d.enabled {
        d.status.as_str()
    } else {
        "Remote access is off"
    };
    c.surface(
        rect(left, y + 56., 8., 8.),
        if d.online { Tok::Accent } else { Tok::Text2 },
        4.,
    );
    c.label(
        rect(left + 16., y + 47., w - 80., 24.),
        status,
        Tok::Text2,
        12.,
        false,
    );
    c.surface(rect(left, y + 82., w - 48., 1.), Tok::Border, 0.);
    let top = y + 99.;
    if let Some(p) = &d.pending {
        c.label(
            rect(left, top, w - 48., 30.),
            format!("Pair with {}?", p.name),
            Tok::Text,
            18.,
            true,
        );
        c.label(
            rect(left, top + 36., w - 48., 23.),
            "Approve only if the other device shows this same code.",
            Tok::Text2,
            14.,
            false,
        );
        c.label(
            rect(left, top + 68., w - 48., 52.),
            format!("{}  {}", &p.code[..3], &p.code[3..]),
            Tok::AccentFg,
            33.,
            true,
        );
        c.label(
            rect(left, top + 131., w - 48., 25.),
            "This grants full access to your files, agents and shell.",
            Tok::Text,
            13.,
            true,
        );
        c.label(
            rect(left, top + 161., w - 48., 24.),
            format!(
                "Allow once ends on disconnect. Request expires in {} s.",
                d.seconds
            ),
            Tok::Text2,
            12.,
            false,
        );
        c.button(
            rect(right - 324., bottom - 34., 76., 34.),
            "Deny",
            Device(D::Decide(p.request.clone(), Decision::Deny)),
            false,
        );
        c.button(
            rect(right - 238., bottom - 34., 118., 34.),
            "Remember",
            Device(D::Decide(p.request.clone(), Decision::Remember)),
            false,
        );
        c.button(
            rect(right - 110., bottom - 34., 110., 34.),
            "Allow once",
            Device(D::Decide(p.request.clone(), Decision::Once)),
            true,
        );
    } else if d.invite.is_some() {
        let side = (bottom - top).min(266.).min(w * 0.42).floor();
        let qy = (top + (bottom - top - side) / 2.).floor();
        if let Some(handle) = &v.qr {
            c.commands.spawn((
                Chrome,
                bounds(rect(left, qy, side, side)),
                ImageNode::new(handle.clone()),
                GlobalZIndex(12),
                Pickable::IGNORE,
            ));
        }
        let start = left + side + 24.;
        let space = right - start;
        c.label(
            rect(start, top + 4., space, 30.),
            "Pair a device",
            Tok::Text,
            18.,
            true,
        );
        let lines = if d.client_url.is_empty() {
            [
                "Open the Cormac web client",
                "on the other device. Choose",
                "Scan QR code or paste the invitation.",
            ]
        } else {
            [
                "Scan with the other device’s camera.",
                "Open the link, then check the code",
                "on both screens before approving.",
            ]
        };
        for (i, line) in lines.iter().enumerate() {
            c.label(
                rect(start, top + 42. + i as f32 * 21., space, 21.),
                *line,
                Tok::Text2,
                13.,
                false,
            );
        }
        c.label(
            rect(start, top + 116., space, 26.),
            format!(
                "One use   ·   {}:{:02} left",
                d.seconds / 60,
                d.seconds % 60
            ),
            Tok::AccentFg,
            13.,
            true,
        );
        c.button(
            rect(start, bottom - 34., space - 88., 34.),
            "Copy invitation",
            CopyInvite,
            true,
        );
        c.button(
            rect(right - 80., bottom - 34., 80., 34.),
            "Cancel",
            Device(D::Cancel),
            false,
        );
    } else {
        c.label(
            rect(left, top, w - 216., 26.),
            "Access from another device",
            Tok::Text,
            15.,
            true,
        );
        c.label(
            rect(left, top + 27., w - 210., 23.),
            "Trusted devices can use your shell, agents and files.",
            Tok::Text2,
            12.,
            false,
        );
        if d.enabled {
            c.button(
                rect(right - 124., top, 124., 30.),
                "Pair device",
                Device(D::Invite),
                true,
            );
            c.button(
                rect(right - 195., y + 15., 140., 26.),
                "Turn off remote",
                Device(D::Disable),
                false,
            );
        } else {
            c.button(
                rect(right - 132., top, 132., 30.),
                "Enable iroh",
                Device(D::Enable),
                true,
            );
        }
        let hint = if d.client_url.is_empty() {
            "Use Scan QR code in the web client".into()
        } else {
            short(&d.client_url, 48)
        };
        c.label(
            rect(left, top + 60., w - 223., 28.),
            hint,
            Tok::Text2,
            12.,
            false,
        );
        c.button(
            rect(right - 132., top + 60., 132., 28.),
            "Set client URL…",
            Show(MacPath(PathUse::ClientUrl)),
            false,
        );
        c.label(
            rect(left, top + 105., w - 170., 25.),
            format!("Trusted devices   ·   {}", d.trusted.len()),
            Tok::Text,
            14.,
            true,
        );
        let rows = ((bottom - top - 132.) / 44.).floor().max(1.) as usize;
        v.skip = v.skip.min(d.trusted.len().saturating_sub(rows));
        if v.skip > 0 {
            c.button(
                rect(right - 86., top + 104., 38., 24.),
                "↑",
                DevicePage(-1),
                false,
            );
        }
        if v.skip + rows < d.trusted.len() {
            c.button(
                rect(right - 38., top + 104., 38., 24.),
                "↓",
                DevicePage(1),
                false,
            );
        }
        if d.trusted.is_empty() {
            c.label(
                rect(left, top + 143., w - 48., 24.),
                "No devices paired yet.",
                Tok::Text2,
                13.,
                false,
            );
        }
        for (i, t) in d.trusted.iter().skip(v.skip).take(rows).enumerate() {
            let ty = top + 136. + i as f32 * 44.;
            c.surface(rect(left, ty, w - 48., 40.), Tok::Field, 8.);
            c.label(
                rect(left + 10., ty, w - 330., 40.),
                short(&t.name, 28),
                Tok::Text,
                13.,
                true,
            );
            c.label(
                rect(right - 257., ty, 158., 40.),
                format!(
                    "{}  ·  {}",
                    if t.temporary {
                        "Once"
                    } else if t.connected {
                        "Online"
                    } else {
                        "Offline"
                    },
                    short(&t.id, 9)
                ),
                Tok::Text2,
                12.,
                false,
            );
            c.button(
                rect(right - 87., ty + 6., 80., 28.),
                "Revoke",
                Device(D::Revoke(t.id.clone())),
                false,
            );
        }
    }
}
