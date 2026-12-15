//! The Routing tab of the PACS window: autorouting rules (Horos/IsiX
//! "autorouting", `crate::net::routing`), sending what arrives through the
//! receiver or a watch folder to other DICOM nodes.

use std::path::PathBuf;

use eframe::egui;

use super::ViewerApp;
use crate::i18n::{l, lf};
use crate::net::routing::{FilterType, RoutingRule, Schedule};

impl ViewerApp {
    pub(super) fn load_routing(&mut self) {
        if let Some(db) = &self.db {
            self.routing_rules = db.get_setting("routing_rules").and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
            self.routing_on = db.get_setting("routing_on").is_some_and(|v| v == "1");
        }
    }

    fn save_routing(&self) {
        if let Some(db) = &self.db {
            if let Ok(j) = serde_json::to_string(&self.routing_rules) {
                let _ = db.set_setting("routing_rules", &j);
            }
            let _ = db.set_setting("routing_on", if self.routing_on { "1" } else { "0" });
        }
    }

    fn routing_delivery(&self, ctx: &egui::Context) -> crate::net::routing_app::AppDelivery {
        let (tx, ctx) = (self.pacs_tx.clone(), ctx.clone());
        crate::net::routing_app::AppDelivery {
            nodes: self.pacs_nodes.clone(),
            me: self.pacs_listener(),
            report: Box::new(move |m| {
                let _ = tx.send(super::PacsBgResult::Routing(m));
                ctx.request_repaint();
            }),
        }
    }

    /// After a scan of what arrived (receiver, watch folder): apply the rules.
    pub(super) fn route_new_arrivals(&mut self, ctx: &egui::Context) {
        let pending: Vec<PathBuf> = std::mem::take(&mut self.routing_pending);
        if pending.is_empty() || !self.routing_on || self.routing_rules.iter().all(|r| !r.activated) {
            return;
        }
        let Some(index) = self.index.clone() else { return };
        let files = crate::net::routing_app::arrived_files(&index, &pending);
        if files.is_empty() {
            return;
        }
        let catalog = crate::net::routing_app::LibraryCatalog {
            index,
            commented: self.study_comments.keys().cloned().collect(),
            me: self.pacs_listener(),
        };
        let history = crate::crash_log::app_data_dir().join("previous_routing.json");
        crate::net::routing_app::route(
            self.routing_rules.clone(),
            files,
            catalog,
            self.routing_delivery(ctx),
            self.routing_queue.clone(),
            history,
        );
    }

    /// Every minute, try again what failed (IsiX drains its queue regularly).
    pub(super) fn poll_routing(&mut self, ctx: &egui::Context) {
        if self.routing_next_drain.elapsed() < std::time::Duration::from_secs(60) {
            return;
        }
        self.routing_next_drain = std::time::Instant::now();
        let waiting = self.routing_queue.try_lock().map(|q| !q.orders.is_empty()).unwrap_or(false);
        if waiting {
            crate::net::routing_app::drain_later(self.routing_queue.clone(), self.routing_delivery(ctx));
        }
    }

    fn schedule_text(s: &Schedule) -> String {
        match s {
            Schedule::Now => l("at once", "al momento").to_string(),
            Schedule::AfterHours(h) => lf("after {h} h", "tras {h} h", &[("h", h)]),
            Schedule::Window { from, to } => lf("between {from} and {to}", "entre {from} y {to}", &[("from", from), ("to", to)]),
        }
    }

    pub(super) fn draw_routing_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(l(
            "Studies that arrive through the receiver or a watch folder are sent on to other DICOM nodes by these rules (autorouting).",
            "Los estudios que llegan por el receptor o una carpeta vigilada se reenvían a otros nodos DICOM según estas reglas (enrutamiento automático).",
        ));
        if ui.checkbox(&mut self.routing_on, l("Route incoming studies", "Enrutar los estudios que llegan")).changed() {
            self.save_routing();
        }
        ui.separator();
        let (mut edit, mut delete, mut changed) = (None, None, false);
        egui::Grid::new("routing_rules").striped(true).num_columns(5).show(ui, |ui| {
            for (i, r) in self.routing_rules.iter_mut().enumerate() {
                changed |= ui.checkbox(&mut r.activated, "").changed();
                ui.label(egui::RichText::new(&r.name).strong());
                let what = if r.filter == Default::default() {
                    l("everything", "todo").to_string()
                } else {
                    [r.filter.modality.as_str(), r.filter.text.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
                };
                ui.label(format!("{what} → {} ({})", r.destination, Self::schedule_text(&r.schedule)));
                if ui.small_button(l("Edit…", "Editar…")).clicked() {
                    edit = Some(i);
                }
                if ui.small_button(l("Delete", "Eliminar")).clicked() {
                    delete = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = delete {
            self.routing_rules.remove(i);
            changed = true;
        }
        if changed {
            self.save_routing();
        }
        if let Some(i) = edit {
            self.routing_edit = Some((Some(i), self.routing_rules[i].clone()));
        }
        ui.horizontal(|ui| {
            if ui.button(l("New rule…", "Nueva regla…")).clicked() {
                let destination = self.pacs_nodes.first().map(|n| n.name.clone()).unwrap_or_default();
                self.routing_edit = Some((None, RoutingRule { name: l("New rule", "Nueva regla").to_string(), destination, ..Default::default() }));
            }
            let waiting: usize = self.routing_queue.try_lock().map(|q| q.orders.iter().map(|o| o.files.len()).sum()).unwrap_or(0);
            if waiting > 0 {
                ui.label(lf("{n} image(s) waiting to be sent again.", "{n} imagen(es) esperando reenvío.", &[("n", &waiting)]));
                if ui.button(l("Try now", "Intentar ahora")).clicked() {
                    crate::net::routing_app::drain_later(self.routing_queue.clone(), self.routing_delivery(ctx));
                }
            }
        });
    }

    /// The window that makes or changes a rule.
    pub(super) fn draw_routing_editor(&mut self, ctx: &egui::Context) {
        let Some((index, mut r)) = self.routing_edit.take() else { return };
        let (mut save, mut keep) = (false, true);
        let nodes: Vec<String> = self.pacs_nodes.iter().map(|n| n.name.clone()).collect();
        egui::Window::new(l("Routing rule", "Regla de enrutamiento"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Grid::new("routing_rule_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(l("Name", "Nombre"));
                    ui.text_edit_singleline(&mut r.name);
                    ui.end_row();
                    ui.label(l("Send to", "Enviar a"));
                    egui::ComboBox::from_id_salt("routing_dest").selected_text(r.destination.clone()).show_ui(ui, |ui| {
                        for n in &nodes {
                            ui.selectable_value(&mut r.destination, n.clone(), n);
                        }
                    });
                    ui.end_row();
                    ui.label(l("Modality", "Modalidad"));
                    ui.add(egui::TextEdit::singleline(&mut r.filter.modality).desired_width(60.0).hint_text(l("any", "cualquiera")));
                    ui.end_row();
                    ui.label(l("Contains", "Contiene"));
                    ui.add(egui::TextEdit::singleline(&mut r.filter.text).hint_text(l("Name, ID, description or accession", "Nombre, ID, descripción o acceso")));
                    ui.end_row();
                    ui.label(l("Which files", "Qué archivos"));
                    let label = |t: FilterType| match t {
                        FilterType::All => l("Every image", "Todas las imágenes"),
                        FilterType::Imported => l("Received or imported", "Recibidas o importadas"),
                        FilterType::Generated => l("Made in SekhmetX", "Hechas en SekhmetX"),
                    };
                    egui::ComboBox::from_id_salt("routing_type").selected_text(label(r.filter_type)).show_ui(ui, |ui| {
                        for t in [FilterType::All, FilterType::Imported, FilterType::Generated] {
                            ui.selectable_value(&mut r.filter_type, t, label(t));
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut r.images_only, l("Images only", "Solo imágenes"));
                    ui.end_row();
                    ui.label(l("Earlier studies", "Estudios previos"));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut r.previous_studies).range(0..=10));
                        ui.checkbox(&mut r.previous_modality, l("same modality", "misma modalidad"));
                        ui.checkbox(&mut r.previous_description, l("similar description", "descripción similar"));
                    });
                    ui.end_row();
                    ui.label(l("Retries if it fails", "Reintentos si falla"));
                    ui.add(egui::DragValue::new(&mut r.failure_retry).range(0..=20));
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut r.cfind_test, l("Ask the node first whether it has the study already", "Preguntar antes al nodo si ya tiene el estudio"));
                    ui.end_row();
                    ui.label(l("When", "Cuándo"));
                    ui.horizontal(|ui| {
                        let mut kind = match r.schedule {
                            Schedule::Now => 0,
                            Schedule::AfterHours(_) => 1,
                            Schedule::Window { .. } => 2,
                        };
                        let before = kind;
                        ui.selectable_value(&mut kind, 0, l("At once", "Al momento"));
                        ui.selectable_value(&mut kind, 1, l("After some hours", "Tras unas horas"));
                        ui.selectable_value(&mut kind, 2, l("Between times", "Entre horas"));
                        if kind != before {
                            r.schedule = match kind {
                                1 => Schedule::AfterHours(2),
                                2 => Schedule::Window { from: "21:00".into(), to: "06:00".into() },
                                _ => Schedule::Now,
                            };
                        }
                        match &mut r.schedule {
                            Schedule::AfterHours(h) => {
                                ui.add(egui::DragValue::new(h).range(1..=72).suffix(" h"));
                            }
                            Schedule::Window { from, to } => {
                                ui.add(egui::TextEdit::singleline(from).desired_width(50.0));
                                ui.label("–");
                                ui.add(egui::TextEdit::singleline(to).desired_width(50.0));
                            }
                            Schedule::Now => {}
                        }
                    });
                    ui.end_row();
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let ok = !r.name.trim().is_empty() && !r.destination.is_empty();
                    if ui.add_enabled(ok, egui::Button::new(l("Save", "Guardar"))).clicked() {
                        save = true;
                        keep = false;
                    }
                    if ui.button(l("Cancel", "Cancelar")).clicked() {
                        keep = false;
                    }
                });
            });
        if save {
            r.filter.modality = r.filter.modality.trim().to_ascii_uppercase();
            match index {
                Some(i) if i < self.routing_rules.len() => self.routing_rules[i] = r.clone(),
                _ => self.routing_rules.push(r.clone()),
            }
            self.save_routing();
        }
        if keep {
            self.routing_edit = Some((index, r));
        }
    }
}

impl ViewerApp {
    pub(super) fn load_receiver_settings(&mut self) {
        if let Some(db) = &self.db {
            self.scp_share = db.get_setting("scp_share").is_some_and(|v| v == "1");
            self.scp_only_listed = db.get_setting("scp_only_listed").is_some_and(|v| v == "1");
            self.scp_allow = db.get_setting("scp_allow").and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
        }
    }

    fn save_receiver_settings(&self) {
        if let Some(db) = &self.db {
            let _ = db.set_setting("scp_share", if self.scp_share { "1" } else { "0" });
            let _ = db.set_setting("scp_only_listed", if self.scp_only_listed { "1" } else { "0" });
            if let Ok(j) = serde_json::to_string(&self.scp_allow) {
                let _ = db.set_setting("scp_allow", &j);
            }
        }
    }

    /// The receiver's settings: answering searches, and which devices may connect.
    pub(super) fn draw_receiver_settings(&mut self, ui: &mut egui::Ui) {
        let running = self.scp_stop.is_some();
        let mut changed = false;
        ui.add_enabled_ui(!running, |ui| {
            changed |= ui
                .checkbox(&mut self.scp_share, l("Answer other machines' searches and send studies they ask for (C-FIND, C-MOVE)", "Responder búsquedas de otros equipos y enviar los estudios que pidan (C-FIND, C-MOVE)"))
                .on_hover_text(l(
                    "Other DICOM devices can then see and retrieve this library's studies: turn on only on a trusted network, ideally with the device list below. C-MOVE sends only to the nodes configured above, by their AE title.",
                    "Otros equipos DICOM podrán ver y traer los estudios de esta biblioteca: actívelo solo en una red de confianza, idealmente con la lista de equipos de abajo. C-MOVE envía solo a los nodos configurados arriba, por su AE title.",
                ))
                .changed();
            changed |= ui.checkbox(&mut self.scp_only_listed, l("Accept only these devices", "Aceptar solo estos equipos")).changed();
            if self.scp_only_listed {
                let mut remove = None;
                egui::Grid::new("scp_allow").num_columns(4).show(ui, |ui| {
                    for (i, e) in self.scp_allow.iter_mut().enumerate() {
                        changed |= ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(110.0).hint_text(l("Name", "Nombre"))).changed();
                        changed |= ui.add(egui::TextEdit::singleline(&mut e.ae_title).desired_width(110.0).hint_text("AE title")).changed();
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut e.address).desired_width(140.0).hint_text(l("address or subnet (any)", "dirección o subred (cualquiera)")))
                            .changed();
                        if ui.small_button("✕").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove {
                    self.scp_allow.remove(i);
                    changed = true;
                }
                if ui.small_button(l("Add device", "Agregar equipo")).clicked() {
                    self.scp_allow.push(Default::default());
                    changed = true;
                }
            }
        });
        if running {
            ui.label(egui::RichText::new(l("Stop the listener to change these.", "Detenga el receptor para cambiar esto.")).small());
        }
        if changed {
            self.save_receiver_settings();
        }
    }
}
