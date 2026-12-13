//! Port of the JUCE-free logic of `src/ui/PluginsOffPanel.cpp`: the rows of the "third-party
//! plugins are off" window, their state tags, the failed plugin's reason and the buttons'
//! enable rules. The list, the engine and switching plugins on are host glue.

/// One hosted plugin in the project (`pluginhold::Use`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    pub id: String,
    pub name: String,
    pub off: bool,
    pub instruments: i32,
    pub effects: i32,
    /// "Channel: Lead", "Master", "Insert 3: Vocals", each maybe with " (Patcher)"
    pub used_by: Vec<String>,
}

/// The tag on a row's right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateTag {
    Off,
    On,
    DidNotLoad,
}

pub fn title(plugins_off: bool) -> &'static str {
    if plugins_off { "Third-party plugins are off" } else { "Third-party plugins are on" }
}

/// The host's own line for a plugin that did not come up is "name: reason".
pub fn failure_of(u: &Use, failed: &[String]) -> String {
    let prefix = format!("{}:", u.name);
    for line in failed {
        if let Some(reason) = line.strip_prefix(&prefix) {
            return reason.trim().to_owned();
        }
    }
    String::new()
}

pub fn state_tag(u: &Use, failed: &[String]) -> StateTag {
    if u.off {
        StateTag::Off
    } else if !failure_of(u, failed).is_empty() {
        StateTag::DidNotLoad
    } else {
        StateTag::On
    }
}

/// The second line of a row: the failure, or the slot count and where it is used.
pub fn row_line(u: &Use, failed: &[String]) -> String {
    let failure = if u.off { String::new() } else { failure_of(u, failed) };
    if !failure.is_empty() {
        return failure;
    }
    let where_: Vec<String> = u.used_by.iter().map(|w| owner_text(w)).collect();
    format!("{} slot(s)  ·  {}", u.instruments + u.effects, where_.join(", "))
}

/// "Switch on" is for the chosen plugin, and only while it is off.
pub fn can_switch_on(uses: &[Use], selected: i32) -> bool {
    selected >= 0 && selected < uses.len() as i32 && uses[selected as usize].off
}

/// "Switch all on" while any plugin is still off.
pub fn can_switch_all(uses: &[Use]) -> bool {
    uses.iter().any(|u| u.off)
}

/// A pluginhold owner in the UI language: "Channel: Lead", "Master", "Insert 3: Vocals".
pub fn owner_text(owner: &str) -> String {
    if let Some(rest) = owner.strip_prefix("Channel: ") {
        return format!("Channel: {rest}");
    }
    if let Some(rest) = owner.strip_prefix("Master") {
        return format!("Master{rest}");
    }
    if let Some(rest) = owner.strip_prefix("Insert ") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        return format!("Insert {digits}{}", &rest[digits.len()..]);
    }
    owner.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn use_(name: &str, off: bool) -> Use {
        Use {
            id: format!("id-{name}"),
            name: name.to_owned(),
            off,
            instruments: 2,
            effects: 1,
            used_by: vec!["Channel: Lead".to_owned(), "Insert 3: Vocals".to_owned()],
        }
    }

    #[test]
    fn owner_names() {
        assert_eq!(owner_text("Channel: Lead"), "Channel: Lead");
        assert_eq!(owner_text("Master"), "Master");
        assert_eq!(owner_text("Master (Patcher)"), "Master (Patcher)");
        assert_eq!(owner_text("Insert 3: Vocals"), "Insert 3: Vocals");
        assert_eq!(owner_text("Insert 12 (Patcher)"), "Insert 12 (Patcher)");
        assert_eq!(owner_text("Something else"), "Something else");
    }

    #[test]
    fn state_and_line_follow_the_failures() {
        let failed = vec!["Test Verb: the plugin crashed".to_owned()];
        let off = use_("Test Verb", true);
        let on = use_("Test Verb", false);
        assert_eq!(state_tag(&off, &failed), StateTag::Off);
        assert_eq!(state_tag(&on, &failed), StateTag::DidNotLoad);
        assert_eq!(state_tag(&on, &[]), StateTag::On);
        // a switched-off plugin's failure is not looked for
        assert_eq!(failure_of(&off, &failed), "the plugin crashed");
        assert_eq!(row_line(&off, &failed), "3 slot(s)  ·  Channel: Lead, Insert 3: Vocals");
        assert_eq!(row_line(&on, &failed), "the plugin crashed");
    }

    #[test]
    fn buttons_follow_the_selection_and_off_rows() {
        let uses = vec![use_("A", true), use_("B", false)];
        assert!(can_switch_on(&uses, 0));
        assert!(!can_switch_on(&uses, 1));
        assert!(!can_switch_on(&uses, -1));
        assert!(!can_switch_on(&uses, 2));
        assert!(can_switch_all(&uses));
        assert!(!can_switch_all(&uses[1..]));
        assert_eq!(title(true), "Third-party plugins are off");
        assert_eq!(title(false), "Third-party plugins are on");
    }
}
