//! Explicit combinational import. Skip only known metadata and whole
//! ineligible cells. Retained logic and delay tables use the strict parser.
use super::*;

pub(super) fn metadata(parent: &str, key: &str) -> bool {
    match parent {
        "library" => matches!(
            key,
            "date"
                | "comment"
                | "technology"
                | "in_place_swap_mode"
                | "library_features"
                | "leakage_power_unit"
                | "voltage_unit"
                | "current_unit"
                | "pulling_resistance_unit"
                | "nom_process"
                | "nom_temperature"
                | "nom_voltage"
                | "voltage_map"
                | "define"
                | "operating_conditions"
                | "default_operating_conditions"
                | "slew_lower_threshold_pct_fall"
                | "slew_lower_threshold_pct_rise"
                | "slew_upper_threshold_pct_fall"
                | "slew_upper_threshold_pct_rise"
                | "input_threshold_pct_fall"
                | "input_threshold_pct_rise"
                | "output_threshold_pct_fall"
                | "output_threshold_pct_rise"
                | "default_leakage_power_density"
                | "default_cell_leakage_power"
                | "default_inout_pin_cap"
                | "default_input_pin_cap"
                | "default_output_pin_cap"
                | "default_fanout_load"
                | "default_max_transition"
                | "wire_load"
                | "default_wire_load"
                | "power_lut_template"
        ),
        "cell" => matches!(
            key,
            "cell_leakage_power" | "leakage_power" | "drive_strength" | "dont_use" | "dont_touch"
        ),
        "pin" => matches!(
            key,
            "internal_power" | "related_ground_pin" | "related_power_pin" | "max_capacitance"
        ),
        "pg_pin" => key == "voltage_name",
        "timing" => key == "sdf_cond",
        _ => false,
    }
}

impl<'a> Parser<'a> {
    // Balance delimiters in skipped data without interpreting power tables
    // or state-machine syntax. Braces inside comments and strings are inert.
    fn balanced(&mut self, open: char, close: char) -> Result<(), LibError> {
        self.expect(open)?;
        let mut depth = 1;
        while depth != 0 {
            self.skip()?;
            let ch = self
                .rest()
                .chars()
                .next()
                .ok_or_else(|| error("unterminated Liberty group"))?;
            self.pos += ch.len_utf8();
            if ch == '"' {
                loop {
                    let c = self
                        .rest()
                        .chars()
                        .next()
                        .ok_or_else(|| error("unterminated Liberty string"))?;
                    self.pos += c.len_utf8();
                    if c == '"' {
                        break;
                    }
                    if c == '\\' {
                        self.pos += self
                            .rest()
                            .chars()
                            .next()
                            .ok_or_else(|| error("unterminated escape"))?
                            .len_utf8();
                    }
                }
            } else if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
            }
        }
        Ok(())
    }

    pub(super) fn skip_item(&mut self) -> Result<(), LibError> {
        if self.take(':')? {
            self.skip()?;
            if self.rest().starts_with('"') {
                self.quoted()?;
            } else {
                self.word()?;
            }
        } else {
            self.balanced('(', ')')?;
            self.skip()?;
            if self.rest().starts_with('{') {
                return self.balanced('{', '}');
            }
        }
        self.expect(';')
    }

    // Scan before decoding any pin so eligibility is independent of declaration order.
    pub(super) fn excluded_cell(&mut self) -> Result<bool, LibError> {
        let start = self.pos;
        self.expect('(')?;
        let name = self.name()?;
        if !self.seen.insert(name) {
            return Err(error(format!("duplicate cell {name}")));
        }
        self.expect(')')?;
        self.expect('{')?;
        let mut reason = None;
        while !self.take('}')? {
            let key = self.word()?;
            match key {
                "dont_use" | "dont_touch" => {
                    self.expect(':')?;
                    match self.word()? {
                        "true" => reason = Some(key),
                        "false" => (),
                        _ => return Err(error("expected true or false")),
                    }
                    self.expect(';')?;
                }
                "pin" if reason.is_none() => {
                    self.balanced('(', ')')?;
                    self.expect('{')?;
                    while !self.take('}')? {
                        if self.word()? == "three_state" {
                            reason = Some("three_state");
                        }
                        self.skip_item()?;
                    }
                }
                _ => {
                    if matches!(
                        key,
                        "ff" | "latch" | "statetable" | "clock_gating_integrated_cell"
                    ) && reason.is_none()
                    {
                        reason = Some(key);
                    }
                    self.skip_item()?;
                }
            }
        }
        if let Some(why) = reason {
            self.excluded.insert(name.to_owned(), why.to_owned());
            Ok(true)
        } else {
            self.pos = start;
            Ok(false)
        }
    }
}
