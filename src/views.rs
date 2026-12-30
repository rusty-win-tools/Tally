use super::*;

fn currency_picker(ui: &mut Ui, id: impl std::hash::Hash, code: &mut String) -> bool {
    let before = code.clone();
    ComboBox::from_id_salt(id)
        .width(76.)
        .selected_text(code.as_str())
        .show_ui(ui, |ui| {
            for c in CURRENCIES {
                ui.selectable_value(code, c.to_owned(), c);
            }
        });
    *code != before
}

fn edit_line(ui: &mut Ui, row: &mut Item, n: usize, remove: &mut Option<usize>) -> bool {
    let mut changed = ui
        .checkbox(&mut row.included, "")
        .on_hover_text("Include this row")
        .changed();
    changed |= ui
        .add(
            TextEdit::singleline(&mut row.name)
                .desired_width(140.)
                .char_limit(100)
                .hint_text("Item"),
        )
        .on_hover_text(if row.source.is_empty() {
            "Typed amount"
        } else {
            &row.source
        })
        .changed();
    changed |= ui
        .add(
            TextEdit::singleline(&mut row.price)
                .desired_width(94.)
                .char_limit(32)
                .hint_text("0.00"),
        )
        .changed();
    changed |= currency_picker(ui, ("currency", n), &mut row.currency);
    changed |= ui
        .add(DragValue::new(&mut row.quantity).range(1..=100_000))
        .changed();
    ComboBox::from_id_salt(("period", n))
        .width(102.)
        .selected_text(row.period.label())
        .show_ui(ui, |ui| {
            for period in Period::ALL {
                changed |= ui
                    .selectable_value(&mut row.period, period, period.label())
                    .changed();
            }
        });
    changed |= ui
        .checkbox(&mut row.taxable, "")
        .on_hover_text("Apply the estimate tax rate")
        .changed();
    if p::glyph_button(ui, "\u{e711}", "Remove this line").clicked() {
        *remove = Some(n);
    }
    changed
}

fn lines(ui: &mut Ui, id: &str, items: &mut [Item], remove: &mut Option<usize>) -> bool {
    let mut changed = false;
    ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Grid::new((id, "items"))
                .min_col_width(26.)
                .spacing([10., 8.])
                .striped(true)
                .show(ui, |ui| {
                    for title in [
                        "Use", "Item", "Price", "Currency", "Qty", "Billing", "Tax", "",
                    ] {
                        ui.strong(title);
                    }
                    ui.end_row();
                    for (n, item) in items.iter_mut().enumerate() {
                        changed |= edit_line(ui, item, n, remove);
                        ui.end_row();
                    }
                });
        });
    changed
}

impl eframe::App for Tally {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request(ctx, Command::Close);
        }
        let hot = self
            .hotkey
            .as_ref()
            .and_then(native::Hotkey::take)
            .is_some();
        if self.worker.is_none() && self.pending.is_none() && !self.quitting {
            if hot || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F8)) {
                self.request(ctx, Command::Read(Source::Region));
            } else if let Some(file) = p::dropped(ctx).into_iter().next() {
                self.file(ctx, file);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
                self.request(ctx, Command::Open(None));
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S)) {
                self.save(ctx);
            }
        }
        let shortcut = if self.hotkey.is_some() {
            "Ctrl+Alt+Y   Capture"
        } else {
            "F8   Capture here"
        };
        self.shell.nav(ctx, &mut self.tab, &PAGES, shortcut);
        let t = self.shell.t;
        TopBottomPanel::bottom("status")
            .frame(
                Frame::NONE
                    .fill(t.panel)
                    .inner_margin(Margin::symmetric(16, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(task) = &self.worker {
                        ui.spinner();
                        ui.label(task.label);
                    } else {
                        ui.label(p::small(
                            t,
                            if self.dirty {
                                "Unsaved estimate"
                            } else {
                                "Local estimate"
                            },
                        ));
                        ui.separator();
                        ui.label(p::small(
                            t,
                            if self.hotkey.is_some() {
                                "Ctrl+Alt+Y anywhere or F8 here to capture prices"
                            } else {
                                "Shortcut unavailable. Use F8 to capture prices."
                            },
                        ));
                        if !self.input.is_empty() {
                            ui.label(p::small(t, "Import pending"));
                        }
                    }
                });
            });
        p::body(t).show(ctx, |ui| {
            ui.add_enabled_ui(
                self.worker.is_none() && self.pending.is_none(),
                |ui| match self.tab {
                    1 => self.add_prices(ui),
                    2 => self.rates(ui),
                    3 => self.convert.show(ui, t),
                    _ => self.estimate(ui),
                },
            );
        });
        if self.pending.is_some() {
            let prompt = match self.pending {
                Some(Command::Read(_)) => "Replace the pending price import?",
                Some(Command::Base(_)) => {
                    "Change the base currency and clear the entered exchange rates?"
                }
                _ => "Discard unsaved edits or pending prices?",
            };
            let mut yes = false;
            if p::dialog(ctx, t, prompt, |ui| {
                ui.horizontal(|ui| {
                    yes = ui.button("Discard and continue").clicked();
                    ui.button("Cancel").clicked() || yes
                })
                .inner
            }) && let Some(cmd) = self.pending.take()
                && yes
            {
                self.execute(ctx, cmd);
            }
        }
        self.shell.finish(ctx);
    }
}

impl Tally {
    fn add_prices(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Add prices", |ui| {
            if p::primary(ui, t, "Capture region").clicked() {
                self.request(ui.ctx(), Command::Read(Source::Region));
            }
            if ui.button("Open image").clicked() {
                self.request(ui.ctx(), Command::Read(Source::Browse));
            }
            if ui.button("Clear").clicked() {
                self.clear_input();
            }
        });
        ui.label(p::small(t,format!("Paste text below or drop an image. Unmarked amounts use {}. Review each price and billing period before adding.",self.doc.base)));
        let height = (ui.available_height() * 0.30).clamp(84., 180.);
        ui.horizontal_top(|ui| {
            if let Some((label, texture)) = &self.preview {
                let max = vec2(ui.available_width() * 0.36, height);
                ui.add(egui::Image::new(texture).max_size(max))
                    .on_hover_ui(|ui| {
                        ui.label(label);
                        ui.add(
                            egui::Image::new(texture)
                                .max_size(ui.ctx().content_rect().size() * 0.7),
                        );
                    });
            }
            ui.vertical(|ui| {
                ScrollArea::vertical()
                    .id_salt("paste")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let area = TextEdit::multiline(&mut self.input)
                            .desired_width(f32::INFINITY)
                            .desired_rows(4)
                            .hint_text(
                                "Internet $65 / month\nDelivery $12.50\nInsurance USD 960 yearly",
                            );
                        if ui.add_sized([ui.available_width(), height], area).changed() {
                            self.import.clear();
                        }
                    });
            });
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.input.trim().is_empty(), Button::new("Find prices"))
                .clicked()
            {
                self.detect();
            }
            if !self.import.is_empty() {
                if ui.button("All").clicked() {
                    for i in &mut self.import {
                        i.included = true;
                    }
                }
                if ui.button("None").clicked() {
                    for i in &mut self.import {
                        i.included = false;
                    }
                }
                let count = self.import.iter().filter(|i| i.included).count();
                let error = self
                    .import
                    .iter()
                    .enumerate()
                    .find(|(_, i)| i.included && estimate::price(&i.price).is_err());
                if let Some((i, _)) = error {
                    ui.colored_label(t.warning, format!("Correct or uncheck price {}.", i + 1));
                } else if count + self.doc.items.len() > LIMIT {
                    ui.colored_label(
                        t.warning,
                        format!("Room for {} more lines.", LIMIT - self.doc.items.len()),
                    );
                } else if count != 0
                    && p::primary(ui, t, &format!("Add {count} to estimate")).clicked()
                {
                    self.doc
                        .items
                        .extend(self.import.drain(..).filter(|i| i.included));
                    self.clear_input();
                    self.dirty = true;
                    self.tab = 0;
                }
            }
        });
        ui.separator();
        if self.import.is_empty() {
            ui.label(p::small(t,"Find prices to see an editable preview. Only checked lines will be added, including the original source line."));
        } else {
            let mut remove = None;
            lines(ui, "review", &mut self.import, &mut remove);
            if let Some(i) = remove {
                self.import.remove(i);
            }
        }
    }

    fn rates(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Exchange rates", |ui| {
            if p::primary(ui, t, "Back to estimate").clicked() {
                self.tab = 0;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Show totals in");
            let mut code = self.doc.base.clone();
            if currency_picker(ui, "base", &mut code) {
                self.request(ui.ctx(), Command::Base(code));
            }
        });
        ui.label(p::small(t,"Enter how much one foreign unit is worth in the base currency. Rates are saved in this estimate only. No online lookups."));
        ui.separator();
        ScrollArea::vertical().show(ui,|ui|{
            Grid::new("rates").spacing([16.,10.]).striped(true).show(ui,|ui|{
                for code in CURRENCIES {
                    if code==self.doc.base {continue;}
                    ui.strong(format!("1 {code} ="));
                    let used=self.doc.items.iter().any(|i|i.included && i.currency==code);
                    let mut fx=self.doc.rates.get(code).cloned().unwrap_or_default();
                    if ui.add(TextEdit::singleline(&mut fx).char_limit(22).desired_width(124.).hint_text("Rate")).changed(){
                        self.dirty=true;
                        if fx.trim().is_empty(){self.doc.rates.remove(code);}
                        else{self.doc.rates.insert(code.into(),fx.clone());}
                    }
                    ui.label(&self.doc.base);
                    if !fx.is_empty() && estimate::rate(&fx).is_err(){
                        ui.colored_label(t.warning,"Use a positive rate, up to 6 decimals.");
                    }else if used && fx.is_empty(){
                        ui.colored_label(t.warning,"Required for this estimate");
                    }else if used{
                        ui.label(p::small(t,"In use"));
                    }else{ui.label("");}
                    ui.end_row();
                }
            });
            ui.separator();
            ui.label(p::small(t,"Tax is rounded per payment after conversion. Annual totals use 365 daily, 52 weekly, 12 monthly or 4 quarterly payments."));
        });
    }

    fn estimate(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Estimate", |ui| {
            if p::primary(ui, t, "Add prices").clicked() {
                self.tab = 1;
            }
            if ui.button("Save as").clicked() {
                self.save(ui.ctx());
            }
            if ui.button("Open").clicked() {
                self.request(ui.ctx(), Command::Open(None));
            }
            if ui.button("New").clicked() {
                self.request(ui.ctx(), Command::Reset);
            }
        });
        let totals = self.doc.totals();
        if let Ok(totals) = &totals {
            ui.columns(3, |cols| {
                for (i, (label, value)) in [
                    ("Monthly equivalent", totals.monthly()),
                    ("Annual recurring", totals.recurring),
                    ("First year", totals.first_year()),
                ]
                .into_iter()
                .enumerate()
                {
                    p::panel(&mut cols[i], t, |ui| {
                        ui.label(p::small(t, label));
                        let v = format!("{} {}", self.doc.base, money(value));
                        ui.add(
                            Label::new(RichText::new(&v).font(p::bold(21.)).color(if i == 2 {
                                t.accent
                            } else {
                                t.ink
                            }))
                            .truncate(),
                        )
                        .on_hover_text(v);
                    });
                }
            });
            ui.label(p::small(t,format!("{} included   /   One-time: {}   /   First-year tax included: {}   /   Monthly excludes one-time charges",
                totals.rows,money(totals.once),money(totals.tax))));
        } else if let Err(e) = &totals {
            ui.colored_label(t.warning, format!("Totals paused. {e:#}"));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.doc.items.len() < LIMIT, Button::new("+ Line"))
                .clicked()
            {
                self.doc.items.push(Item::blank(&self.doc.base));
                self.dirty = true;
            }
            if ui.button("Capture").clicked() {
                self.request(ui.ctx(), Command::Read(Source::Region));
            }
            ui.label("Tax %");
            self.dirty |= ui
                .add(
                    TextEdit::singleline(&mut self.doc.tax)
                        .desired_width(55.)
                        .char_limit(10),
                )
                .changed();
            if ui.button("Rates").clicked() {
                self.tab = 2;
            }
            let ready = totals.is_ok_and(|t| t.rows > 0);
            if ui.add_enabled(ready, Button::new("Copy table")).clicked() {
                self.export(ui.ctx(), true);
            }
            if ui.add_enabled(ready, Button::new("Export CSV")).clicked() {
                self.export(ui.ctx(), false);
            }
            if self.undo.is_some()
                && self.doc.items.len() < LIMIT
                && ui.button("Undo remove").clicked()
                && let Some((i, item)) = self.undo.take()
            {
                self.doc.items.insert(i.min(self.doc.items.len()), item);
                self.dirty = true;
            }
        });
        ui.separator();
        if self.doc.items.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e8ef}",
                "Bring prices together",
                "Add a line, paste copied text under Add prices, drop a screenshot or capture a selection. Each amount stays editable.",
            );
            return;
        }
        let mut remove = None;
        self.dirty |= lines(ui, "estimate", &mut self.doc.items, &mut remove);
        if let Some(n) = remove {
            self.undo = Some((n, self.doc.items.remove(n)));
            self.dirty = true;
        }
    }
}
