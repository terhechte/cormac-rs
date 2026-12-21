use super::*;

// Per-viewer mailboxes keep the newest frame and navigation state independently.
// A phone on a slow relay must never block Chromium's frame acknowledgements.
pub(crate) struct Session {
    input: mpsc::Receiver<Action>,
    page: watch::Sender<Option<Output>>,
    frame: watch::Sender<Option<Arc<Vec<u8>>>>,
    visible: bool,
    size: Option<(u16, u16, u8)>,
    resized: u64,
}
impl Session {
    pub(super) fn error(self, error: String) {
        self.page.send_replace(Some(Output::Error(error)));
    }
}
pub(super) struct Desktop {
    pub(super) input: mpsc::Sender<Action>,
    pub(super) page: watch::Receiver<Option<Output>>,
    pub(super) frame: watch::Receiver<Option<Arc<Vec<u8>>>>,
}
pub(super) fn connect(service: &Service, pane: Id) -> Desktop {
    let (tx, input) = mpsc::channel(128);
    let (page, states) = watch::channel(None);
    let (frame, images) = watch::channel(None);
    let _ = service.tx.send(Signal::Browser(
        pane,
        Session {
            input,
            page,
            frame,
            visible: true,
            size: None,
            resized: 0,
        },
    ));
    Desktop {
        input: tx,
        page: states,
        frame: images,
    }
}
pub(super) enum Work {
    Attach(Session),
    Navigate(String),
    Local(Automation, ReplyTx),
    Input(Action),
    View(Option<(u16, u16, u8)>),
}
impl Work {
    pub(super) fn fail(self, msg: &str) {
        match self {
            Self::Attach(s) => s.error(msg.into()),
            Self::Local(_, reply) => {
                let _ = reply.send(Err(msg.into()));
            }
            _ => {}
        }
    }
}
pub(super) struct Hub {
    commands: mpsc::Receiver<Work>,
    views: Vec<Session>,
    viewport: (u16, u16),
    order: u64,
    latest: Option<Output>,
    frame: Option<Arc<Vec<u8>>>,
    pane: Id,
    generation: u64,
    host: mpsc::UnboundedSender<Signal>,
}
impl Hub {
    pub(super) fn new(
        commands: mpsc::Receiver<Work>,
        pane: Id,
        generation: u64,
        host: mpsc::UnboundedSender<Signal>,
    ) -> Self {
        Self {
            commands,
            views: vec![],
            viewport: (880, 640),
            order: 0,
            latest: None,
            frame: None,
            pane,
            generation,
            host,
        }
    }
    pub(super) fn fail(&mut self, reason: String) {
        self.commands.close();
        while let Ok(work) = self.commands.try_recv() {
            work.fail(&reason)
        }
        for view in self.views.drain(..) {
            view.error(reason.clone())
        }
    }
    pub(super) fn emit(&mut self, event: Output) {
        match event {
            Output::Frame(bytes) => {
                let frame = Arc::new(bytes);
                for view in self.views.iter().filter(|v| v.visible) {
                    view.frame.send_replace(Some(frame.clone()));
                }
                self.frame = Some(frame);
            }
            Output::Page { ref url, .. } => {
                if !matches!(&self.latest,Some(Output::Page{url:last,..}) if last==url) {
                    let _ =
                        self.host
                            .send(Signal::BrowserUrl(self.pane, self.generation, url.clone()));
                }
                for view in &self.views {
                    view.page.send_replace(Some(event.clone()));
                }
                self.latest = Some(event);
            }
            Output::Error(e) => self.fail(e),
        }
    }
    // The last visible viewer to resize drives CSS layout. Preserve detail for
    // every visible Retina viewer, even if a 1x device just joined.
    fn view(&mut self) -> Work {
        let mut size = None;
        let mut order = 0;
        let mut scale = 1;
        for v in &self.views {
            if v.visible
                && let Some((w, h, dpi)) = v.size
            {
                if v.resized > order {
                    size = Some((w, h));
                    order = v.resized;
                }
                scale = scale.max(dpi);
            }
        }
        Work::View(size.map(|(w, h)| {
            self.viewport = (w, h);
            (w, h, scale)
        }))
    }
    fn translate(&self, i: usize, action: &mut Action) {
        if let Action::Pointer { x, y, .. } = action
            && let Some((w, h, _)) = self.views[i].size
        {
            let scale = |v: u16, from: u16, to: u16| {
                (u32::from(v.min(from)) * u32::from(to) / u32::from(from)) as u16
            };
            *x = scale(*x, w, self.viewport.0);
            *y = scale(*y, h, self.viewport.1);
        }
    }
    pub(super) fn stopped(&self) -> bool {
        self.commands.is_closed()
    }
    pub(super) async fn next(&mut self) -> Option<Work> {
        std::future::poll_fn(|cx| {
            use std::task::Poll::*;
            if self.stopped() {
                return Ready(None);
            }
            match self.commands.poll_recv(cx) {
                Ready(Some(Work::Attach(view))) => {
                    view.page.send_replace(self.latest.clone());
                    view.frame.send_replace(self.frame.clone());
                    self.views.push(view);
                }
                Ready(other) => return Ready(other),
                Pending => {
                    let mut found = None;
                    for (i, view) in self.views.iter_mut().enumerate() {
                        if let Ready(action) = view.input.poll_recv(cx) {
                            found = Some((i, action));
                            break;
                        }
                    }
                    match found {
                        None => return Pending,
                        Some((i, None)) => {
                            self.views.swap_remove(i);
                        }
                        Some((i, Some(Action::Visible { visible }))) => {
                            let view = &mut self.views[i];
                            view.visible = visible;
                            if visible {
                                view.frame.send_replace(self.frame.clone());
                            }
                        }
                        Some((
                            i,
                            Some(Action::Resize {
                                width,
                                height,
                                scale,
                            }),
                        )) => {
                            self.order += 1;
                            self.views[i].resized = self.order;
                            self.views[i].size = Some((
                                width.clamp(120, 1920),
                                height.clamp(64, 1440),
                                scale.clamp(1, 2),
                            ));
                        }
                        Some((i, Some(mut action))) => {
                            self.translate(i, &mut action);
                            let len = self.views.len();
                            self.views.rotate_left((i + 1) % len);
                            return Ready(Some(Work::Input(action)));
                        }
                    }
                }
            }
            Ready(Some(self.view()))
        })
        .await
    }
}
