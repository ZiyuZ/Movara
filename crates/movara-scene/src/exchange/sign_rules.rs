use super::*;

impl Xml {
    pub(super) fn sign_rules(&mut self, rules: &[SignRule]) {
        if rules.is_empty() {
            return;
        }
        self.start("semantics");
        use SignRule::*;
        for rule in rules {
            self.start(match rule {
                Speed { .. } => "speed",
                Lane { .. } => "lane",
                Priority { .. } => "priority",
                Prohibited { .. } => "prohibited",
                Warning => "warning",
                Routing => "routing",
                StreetName => "streetname",
                Parking => "parking",
                Tourist => "tourist",
                Time { .. } => "supplementaryTime",
                Allows { .. } => "supplementaryAllows",
                Prohibits { .. } => "supplementaryProhibits",
                Distance { .. } => "supplementaryDistance",
                Environment { .. } => "supplementaryEnvironment",
                Explanatory => "supplementaryExplanatory",
            });
            match rule {
                Speed { class, value, unit } | Distance { class, value, unit } => {
                    self.maybe("type", class.as_ref());
                    self.maybe("value", *value);
                    self.maybe("unit", unit.as_ref());
                }
                Lane { class } | Priority { class } | Environment { class } => {
                    self.maybe("type", class.as_ref())
                }
                Time { class, value } => {
                    self.maybe("type", class.as_ref());
                    self.maybe("value", *value);
                }
                Prohibited { users } | Allows { users } | Prohibits { users } => {
                    for user in users {
                        match user {
                            SignUser::Animal => self.start("animal"),
                            SignUser::Person(class) | SignUser::Vehicle(class) => {
                                self.start(if matches!(user, SignUser::Person(_)) {
                                    "person"
                                } else {
                                    "vehicle"
                                });
                                self.start("type");
                                self.0.set_preserve_whitespaces(true);
                                self.0.write_text(class);
                                self.end();
                                self.0.set_preserve_whitespaces(false);
                            }
                        }
                        self.end();
                    }
                }
                Warning | Routing | StreetName | Parking | Tourist | Explanatory => {}
            }
            self.end();
        }
        self.end();
    }
}
