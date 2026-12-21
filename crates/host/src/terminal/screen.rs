//! Headless Rio uses the same parser as the visible hyperUI terminals. Only
//! this parser answers device queries. Both UI emulators are passive mirrors.
use super::*;
use rio_vt::{
    ansi::CursorShape,
    crosswords::{Crosswords, CrosswordsSize, formatter::FormatOptions},
    event::{EventListener, RioEvent, WindowId},
    performer::handler::Processor,
};

#[derive(Clone, Default)]
struct Replies(Arc<Mutex<Vec<u8>>>);
impl EventListener for Replies {
    fn send_event(&self, event: RioEvent, _: WindowId) {
        match event {
            RioEvent::PtyWrite(_, text) => self.0.lock().unwrap().extend(text.as_bytes()),
            RioEvent::FocusReport(_, focus) => self
                .0
                .lock()
                .unwrap()
                .extend(rio_vt::crosswords::focus_report(focus).as_bytes()),
            _ => {}
        }
    }
}

pub(super) struct Screen {
    replies: Replies,
    sequence: u64,
    grid: Crosswords<Replies>,
    parser: Processor,
    partial: Vec<u8>,
}

impl Screen {
    pub fn new() -> Self {
        let replies = Replies::default();
        Self {
            sequence: 0,
            grid: Crosswords::new(
                CrosswordsSize::new(80, 24),
                CursorShape::Block,
                replies.clone(),
                WindowId::from(0),
                0,
                2000,
            ),
            replies,
            parser: Processor::default(),
            partial: Vec::new(),
        }
    }

    pub fn apply(&mut self, event: &ShellEvent) -> u64 {
        match event {
            ShellEvent::Resize(size) => self
                .grid
                .resize(CrosswordsSize::new(size.width.into(), size.height.into())),
            ShellEvent::Output(bytes) => {
                self.parser.advance(&mut self.grid, bytes);
                track_partial(&mut self.partial, bytes);
            }
            ShellEvent::Restore(..) => unreachable!("only a client consumes checkpoints"),
        }
        self.sequence += 1;
        self.sequence
    }

    pub fn take_replies(&self) -> Vec<u8> {
        std::mem::take(&mut *self.replies.0.lock().unwrap())
    }

    pub fn text(&self) -> String {
        self.grid
            .format(FormatOptions::plain().with_scrollback(true))
    }
    pub fn restore(&self) -> ShellEvent {
        ShellEvent::Restore(
            (self.grid.columns() as u16, self.grid.screen_lines() as u16).into(),
            self.snapshot(),
        )
    }
    pub fn checkpoint(&self, pane: Id) -> TerminalFrame {
        TerminalFrame {
            pane,
            sequence: self.sequence,
            op: TerminalOp::Restore(
                self.grid.columns() as u16,
                self.grid.screen_lines() as u16,
                self.snapshot(),
            ),
        }
    }
    fn snapshot(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        // Fall back to both screens without older history for style-heavy logs.
        // Never truncate an encoded screen in the middle of a control sequence.
        if self
            .grid
            .snapshot_to(&mut HistoryBuffer(&mut bytes))
            .is_err()
        {
            bytes = self
                .grid
                .format(FormatOptions::snapshot().with_scrollback(false))
                .into_bytes();
        }
        bytes.extend_from_slice(&self.partial);
        bytes
    }
}

struct HistoryBuffer<'a>(&'a mut Vec<u8>);
impl io::Write for HistoryBuffer<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len() + data.len() > 2 * 1024 * 1024 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// Rio serializes the grid, not the parser. Remember only an unfinished VT
// instruction or UTF-8 character so the next live read can finish it. Treat
// oversized control strings as unsupported rather than growing without bound.
fn track_partial(pending: &mut Vec<u8>, bytes: &[u8]) {
    const LIMIT: usize = 64 * 1024;
    if bytes.is_empty() {
        return;
    }
    let esc = bytes.iter().rposition(|b| *b == 0x1b);
    if esc.is_some() {
        pending.clear();
    }
    let suffix = &bytes[esc.unwrap_or(0)..];
    if (esc.is_some() || !pending.is_empty()) && pending.len() + suffix.len() <= LIMIT {
        pending.extend_from_slice(suffix);
        let incomplete = match pending.as_slice() {
            [0x1b] => true,
            [0x1b, b'[', tail @ ..] => tail.iter().all(|b| (0x20..=0x3f).contains(b)),
            [0x1b, b']' | b'P' | b'_' | b'^' | b'X', tail @ ..] => {
                !tail.iter().any(|b| matches!(b, 7 | 24 | 26))
            }
            [0x1b, tail @ ..] => tail.iter().all(|b| (0x20..=0x2f).contains(b)),
            _ => false,
        };
        if incomplete {
            return;
        }
        if pending[0] >= 0xc2
            && pending.len() <= 3
            && std::str::from_utf8(pending).is_err_and(|e| e.error_len().is_none())
        {
            return;
        }
    }
    pending.clear();
    let tail = &bytes[bytes.len().saturating_sub(3)..];
    if let Some(i) = tail.iter().rposition(|b| *b >= 0xc2)
        && std::str::from_utf8(&tail[i..]).is_err_and(|e| e.error_len().is_none())
    {
        pending.extend_from_slice(&tail[i..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(screen: &mut Screen, bytes: &[u8]) {
        screen.apply(&ShellEvent::Output(bytes.to_vec()));
    }
    fn restored(screen: &Screen) -> Screen {
        let TerminalOp::Restore(w, h, data) = screen.checkpoint(3).op else {
            panic!()
        };
        let mut client = Screen::new();
        client.apply(&ShellEvent::Resize((w, h).into()));
        feed(&mut client, &data);
        client
    }

    #[test]
    fn host_answers_queries_once_at_the_pty_size() {
        let mut host = Screen::new();
        host.apply(&ShellEvent::Resize((92, 35).into()));
        feed(&mut host, b"\x1b[34;90H\x1b[6n");
        assert_eq!(host.take_replies(), b"\x1b[34;90R");
        let _ = host.checkpoint(9);
        assert!(host.take_replies().is_empty());
    }
    #[test]
    fn both_screens_modes_and_late_drawing_survive_long_sessions() {
        let mut host = Screen::new();
        host.apply(&ShellEvent::Resize((101, 33).into()));
        feed(&mut host,b"original shell\x1b[?1049h\x1b[2J\x1b[H\x1b[1;31mVim \xe7\x95\x8c\x1b[0m\x1b[?25l\x1b[?2004h\x1b[?1h");
        feed(&mut host, &b"\x1b[25;4Hrefresh".repeat(24000));
        feed(&mut host, b"\x1b[33;98Hlast\x1b[3;4H");
        let mut client = restored(&host);
        for bytes in [b"new".as_slice(), b"\x1b[?1049l"] {
            feed(&mut host, bytes);
            feed(&mut client, bytes);
            assert_eq!(
                client.grid.snapshot_formatted(),
                host.grid.snapshot_formatted()
            );
        }
        assert!(
            client
                .grid
                .format(FormatOptions::plain())
                .contains("original shell")
        );
    }
    #[test]
    fn checkpoints_between_pty_reads_resume_utf8_csi_and_title_sequences() {
        for bytes in [
            "a界!",
            "a\x1b[31mred!",
            "\x1b]2;title\x07x",
            "\x1b]2;title\x1b\\x",
        ] {
            for at in 1..bytes.len() {
                let mut host = Screen::new();
                feed(&mut host, &bytes.as_bytes()[..at]);
                let mut client = restored(&host);
                for b in &bytes.as_bytes()[at..] {
                    feed(&mut host, &[*b]);
                    feed(&mut client, &[*b]);
                }
                assert_eq!(
                    client.grid.snapshot_formatted(),
                    host.grid.snapshot_formatted(),
                    "{bytes:?} split at {at}"
                );
            }
        }
    }
}
