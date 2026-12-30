use pulse_ui::{self as ui_kit, Palette, egui::*};

struct Family {
    name: &'static str,
    units: &'static [(&'static str, f64, f64)],
}

const FAMILIES: &[Family] = &[
    Family {
        name: "Length",
        units: &[
            ("cm", 0.01, 0.),
            ("in", 0.0254, 0.),
            ("m", 1., 0.),
            ("ft", 0.3048, 0.),
            ("km", 1000., 0.),
            ("mi", 1609.344, 0.),
        ],
    },
    Family {
        name: "Mass",
        units: &[
            ("kg", 1., 0.),
            ("lb", 0.45359237, 0.),
            ("g", 0.001, 0.),
            ("oz", 0.028349523125, 0.),
        ],
    },
    Family {
        name: "Volume",
        units: &[
            ("L", 1., 0.),
            ("US gal", 3.785411784, 0.),
            ("mL", 0.001, 0.),
            ("US fl oz", 0.0295735295625, 0.),
        ],
    },
    Family {
        name: "Temperature",
        units: &[
            ("Celsius", 1., 0.),
            ("Fahrenheit", 5. / 9., -32. * 5. / 9.),
            ("Kelvin", 1., -273.15),
        ],
    },
    Family {
        name: "Time",
        units: &[
            ("min", 60., 0.),
            ("hours", 3600., 0.),
            ("seconds", 1., 0.),
            ("days", 86400., 0.),
        ],
    },
    Family {
        name: "Data",
        units: &[
            ("GB", 1e9, 0.),
            ("GiB", 1073741824., 0.),
            ("MB", 1e6, 0.),
            ("MiB", 1048576., 0.),
            ("bytes", 1., 0.),
        ],
    },
];

#[derive(Default)]
pub struct Converter {
    input: String,
    family: usize,
    from: usize,
}

fn convert(units: &Family, value: f64, from: usize, to: usize) -> f64 {
    let (_, factor, offset) = units.units[from];
    let (_, divisor, origin) = units.units[to];
    (value * factor + offset - origin) / divisor
}

impl Converter {
    pub fn show(&mut self, ui: &mut Ui, t: Palette) {
        ui.heading("Unit converter");
        ui.label(ui_kit::small(t,"Enter one value to see every equivalent. These conversions do not change your estimate."));
        ui_kit::panel(ui, t, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, group) in FAMILIES.iter().enumerate() {
                    if ui
                        .selectable_value(&mut self.family, i, group.name)
                        .changed()
                    {
                        self.from = 0;
                    }
                }
            });
            ui.separator();
            let group = &FAMILIES[self.family];
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.input)
                        .hint_text("Value")
                        .desired_width(180.),
                );
                ComboBox::from_id_salt("from-unit")
                    .selected_text(group.units[self.from].0)
                    .show_ui(ui, |ui| {
                        for (j, (label, _, _)) in group.units.iter().enumerate() {
                            ui.selectable_value(&mut self.from, j, *label);
                        }
                    });
            });
            let Ok(value) = self.input.trim().parse::<f64>() else {
                if !self.input.is_empty() {
                    ui.colored_label(t.warning, "Enter a number, for example 2.54.");
                }
                return;
            };
            for (n, (label, _, _)) in group.units.iter().enumerate() {
                let result = convert(group, value, self.from, n);
                if !result.is_finite() {
                    ui.colored_label(t.warning, "Outside the supported range.");
                    break;
                }
                let formatted = if result != 0. && (result.abs() < 1e-8 || result.abs() > 1e14) {
                    format!("{result:.7e}")
                } else {
                    format!("{result:.9}")
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned()
                };
                ui.push_id(n, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([130., 32.], Label::new(*label).halign(Align::Min));
                        ui.monospace(&formatted);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Copy").clicked() {
                                ui.ctx().copy_text(formatted);
                            }
                        });
                    })
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_temperature_offsets_and_binary_units() {
        assert!((convert(&FAMILIES[3], 212., 1, 2) - 373.15).abs() < 1e-9);
        assert_eq!(convert(&FAMILIES[5], 1., 1, 3), 1024.);
    }
}
