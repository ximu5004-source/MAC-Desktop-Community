use super::*;
use commands::Act;
use desktop_files::remote::{self, Transfer as RemoteJob};
use desktop_kit::components::{Button, ButtonVariant, Switch};

pub(super) struct Form {
    address: Entity<TextInput>,
    user: Entity<TextInput>,
    password: Entity<TextInput>,
    plain: bool,
    gbk: bool,
    control: Progress,
    working: bool,
    _subscriptions: Vec<Subscription>,
}
impl Drop for Form {
    fn drop(&mut self) {
        self.control.cancel()
    }
}
impl Browser {
    pub(super) fn connect_form(&mut self, w: &mut Window, cx: &mut Cx) {
        let address =
            cx.new(|cx| TextInput::new("sftp://server/  或  https://server/dav/", cx).key_stop());
        let user = cx.new(|cx| TextInput::new("帐户", cx).key_stop());
        let password = cx.new(|cx| TextInput::new("密码", cx).key_stop());
        password.update(cx, |v, cx| v.set_masked(true, cx));
        if let Place::Remote { key, .. } = self.pane().place()
            && !key.starts_with("portable://")
        {
            address.update(cx, |v, cx| {
                v.set_text(key, cx);
                v.select_all_text(cx)
            })
        }
        let mut subs = vec![];
        for (i, field) in [&address, &user, &password].into_iter().enumerate() {
            let weak = cx.weak_entity();
            subs.push(w.subscribe(field, cx, move |_, event: &InputEvent, w, cx| {
                let _ = weak.update(cx, |s, cx| match event {
                    InputEvent::Changed => {
                        if let Some(form) = &mut s.server {
                            if i == 0 {
                                form.plain = false
                            }
                            s.err.clear();
                            cx.notify()
                        }
                    }
                    InputEvent::Confirm => s.connect_now(w, cx),
                    InputEvent::Cancel => s.dismiss(w, cx),
                });
            }));
        }
        w.focus(&address.focus_handle(cx), cx);
        self.err.clear();
        self.server = Some(Form {
            address,
            user,
            password,
            plain: false,
            gbk: false,
            control: Default::default(),
            working: false,
            _subscriptions: subs,
        });
        cx.notify();
    }
    pub(super) fn server_key(&mut self, key: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        let Some(form) = &self.server else { return };
        let fields = [&form.address, &form.user, &form.password];
        if fields.iter().any(|e| e.read(cx).is_composing()) {
            return;
        }
        match key.keystroke.key.as_str() {
            "escape" => self.dismiss(w, cx),
            "enter" => self.connect_now(w, cx),
            "tab" => {
                let at = fields
                    .iter()
                    .position(|f| f.focus_handle(cx).is_focused(w))
                    .unwrap_or(0);
                let next = (at + if key.keystroke.modifiers.shift { 2 } else { 1 }) % 3;
                w.focus(&fields[next].focus_handle(cx), cx);
                cx.notify()
            }
            _ => return,
        }
        cx.stop_propagation()
    }
    pub(super) fn connect_now(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(form) = &mut self.server else { return };
        if form.working {
            return;
        }
        let address = form.address.read(cx).committed_text();
        if let Err(e) = remote::address(&address) {
            self.err = e.to_string();
            cx.notify();
            return;
        }
        let user = form.user.read(cx).committed_text();
        let password = zeroize::Zeroizing::new(form.password.read(cx).committed_text());
        let control = form.control.clone();
        let (plain, gbk) = (form.plain, form.gbk);
        form.working = true;
        let id = form.address.entity_id();
        self.err.clear();
        w.focus(&self.focus, cx);
        cx.notify();
        let weak = cx.weak_entity();
        w.spawn(cx, async move |cx| {
            let result = cx
                .background_spawn(async move {
                    remote::login(&address, &user, password, plain, gbk, &control)
                })
                .await;
            let _ = cx.update(|w, cx| {
                let _ = weak.update(cx, |s, cx| {
                    let Some(form) = &mut s.server else { return };
                    if form.address.entity_id() != id {
                        return;
                    }
                    form.working = false;
                    match result {
                        Ok(key) => {
                            s.dismiss(w, cx);
                            s.navigate(
                                Place::Remote {
                                    key,
                                    sub: String::new(),
                                },
                                w,
                                cx,
                            )
                        }
                        Err(e) => {
                            s.err = format!("{e:#}");
                            cx.notify()
                        }
                    }
                });
            });
        })
        .detach()
    }
    pub(super) fn server_sheet(&self, w: &Window, cx: &mut Cx) -> Div {
        let form = self.server.as_ref().unwrap();
        let raw = form.address.read(cx).committed_text();
        let consent = remote::requires_consent(&raw);
        let ftp = raw.trim().to_ascii_lowercase().starts_with("ftp:");
        let mut body = self
            .sheet("连接服务器", 486., 385., cx)
            .child(quiet("SFTP · WebDAV · FTP    登录信息仅在当前会话使用"))
            .child(field("server", &form.address, Some(Icon::Network), w, cx).w_full())
            .child(field("account", &form.user, Some(Icon::Person), w, cx).w_full())
            .child(field("secret", &form.password, Some(Icon::Lock), w, cx).w_full());
        if consent {
            let weak = cx.weak_entity();
            body = body.child(
                row()
                    .h(px(27.))
                    .gap(px(10.))
                    .child(label("允许此次明文连接，密码和文件会以明文传输").flex_1())
                    .child(
                        Switch::new("allow-plain", form.plain)
                            .label("允许本次明文连接")
                            .disabled(form.working)
                            .on_toggle(move |v, _, cx| {
                                let _ = weak.update(cx, |s, cx| {
                                    if let Some(f) = &mut s.server {
                                        f.plain = v;
                                        cx.notify()
                                    }
                                });
                            }),
                    ),
            );
        }
        if ftp {
            let weak = cx.weak_entity();
            body = body.child(
                row()
                    .h(px(27.))
                    .child(label("使用 GBK 文件名").flex_1())
                    .child(
                        Switch::new("legacy-ftp", form.gbk)
                            .label("使用 GBK 文件名")
                            .disabled(form.working)
                            .on_toggle(move |v, _, cx| {
                                let _ = weak.update(cx, |s, cx| {
                                    if let Some(f) = &mut s.server {
                                        f.gbk = v;
                                        cx.notify()
                                    }
                                });
                            }),
                    ),
            );
        }
        if !self.err.is_empty() {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(t::danger())
                    .child(self.err.clone()),
            )
        } else if !consent {
            body = body.child(quiet("SFTP 只连接 OpenSSH 已信任的服务器。"))
        }
        if form.working {
            body = body.child(div().absolute().inset_0().occlude().bg(rgba(0x15192345)))
        }
        body.child(space()).child(
            row()
                .gap(px(10.))
                .justify_end()
                .child(
                    Button::new("cancel-server", "取消")
                        .on_click(cx.listener(|s, _, w, cx| s.dismiss(w, cx))),
                )
                .child(
                    Button::new(
                        "connect-server",
                        if form.working {
                            "连接中…"
                        } else {
                            "连接"
                        },
                    )
                    .variant(ButtonVariant::Primary)
                    .disabled(form.working || raw.trim().is_empty() || consent && !form.plain)
                    .on_click(cx.listener(|s, _, w, cx| s.connect_now(w, cx))),
                ),
        )
    }
    pub(super) fn disconnect(&mut self, w: &mut Window, cx: &mut Cx) {
        let Place::Remote { key, .. } = self.pane().place().clone() else {
            return;
        };
        remote::disconnect(&key);
        self.navigate(Place::Computer, w, cx)
    }
    pub(super) fn transfer_server(&mut self, upload: bool, cx: &mut Cx) {
        let Place::Remote { key, sub } = self.pane().place().clone() else {
            return;
        };
        let targets = self
            .pane()
            .table
            .selected()
            .map(|e| e.item.name.clone())
            .collect::<Vec<_>>();
        if !upload && targets.is_empty() {
            self.message("先选择要下载的项目", cx);
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: upload,
            directories: !upload,
            multiple: upload,
            prompt: Some(
                if upload {
                    "上传所选文件"
                } else {
                    "下载到此处"
                }
                .into(),
            ),
        });
        cx.spawn(async move |weak, cx| {
            let Some(result) = picked.await.ok() else {
                return;
            };
            let _ = weak.update(cx, |s, cx| match result {
                Ok(Some(files)) if !files.is_empty() => {
                    let transfer = if upload {
                        RemoteJob::Upload { key, sub, files }
                    } else {
                        RemoteJob::Download {
                            key,
                            sub,
                            targets,
                            dest: files[0].clone(),
                        }
                    };
                    s.submit(Job::Remote(transfer), cx)
                }
                Err(e) => s.message(e.to_string(), cx),
                _ => (),
            });
        })
        .detach();
    }
    pub(super) fn server_actions(&self, p: &Pane, cx: &mut Cx) -> Div {
        let id = p.id;
        let mut toolbar = row()
            .flex_none()
            .h(px(38.))
            .gap(px(6.))
            .px(px(12.))
            .border_b_1()
            .border_color(t::line());
        for (name, icon, title, command) in [
            ("download", Icon::Download, "下载所选…", Act::Download),
            ("upload", Icon::Upload, "上传文件…", Act::Upload),
            ("mkcol", Icon::FolderPlus, "新建文件夹", Act::NewFolder),
            ("disconnect", Icon::Stop, "断开连接", Act::Disconnect),
        ] {
            if command == Act::Disconnect {
                toolbar = toolbar.child(space())
            }
            toolbar = toolbar.child(
                action((name, id), title, icon, false)
                    .when(p.width >= 426., |d| {
                        d.w_auto().px(px(8.)).gap(px(5.)).child(quiet(title))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.perform(command, w, cx)
                    })),
            );
        }
        toolbar
    }
}
