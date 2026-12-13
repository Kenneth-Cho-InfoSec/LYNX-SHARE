//! Port of the JUCE-free logic of `src/ui/PluginDropUi.h`: the words for a plugin drop a track
//! refused. Showing the box or the status line is host glue. The drop rules are
//! [`crate::plugin_drop`].

use crate::plugin_drop::Error;

/// The message for a refused drop; `none` / `noTrack` fall back to "no track here".
pub fn message(error: Error) -> &'static str {
    match error {
        Error::TooMany => "Can't load more than 20 instruments at once.",
        Error::NoMixerTrack => "No available mixer track was found.",
        Error::NotInstrumentTrack => "This generator can't be used as an instrument track.",
        Error::NoEffectSlot => "There are no available effect slots on the mixer track.",
        Error::OnlyGenerators => "Only generators can be used as instrument tracks.",
        Error::OnlyAudioEffects => "Only audio effects can go on an audio track.",
        Error::NoInsert => "This track plays through no mixer track of its own: the device can't go there",
        Error::NoTrack | Error::None => "There is no track here to take the plugin.",
    }
}

/// FL's box title: "Can't create instrument/audio track" for a missing mixer track, "Error" otherwise.
pub fn title(error: Error) -> &'static str {
    if error == Error::NoMixerTrack { "Can't create instrument/audio track" } else { "Error" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_titles() {
        assert_eq!(message(Error::TooMany), "Can't load more than 20 instruments at once.");
        assert_eq!(message(Error::NoTrack), "There is no track here to take the plugin.");
        assert_eq!(message(Error::None), message(Error::NoTrack));
        assert_eq!(title(Error::NoMixerTrack), "Can't create instrument/audio track");
        assert_eq!(title(Error::TooMany), "Error");
        for error in [
            Error::None,
            Error::TooMany,
            Error::NoMixerTrack,
            Error::NotInstrumentTrack,
            Error::NoEffectSlot,
            Error::OnlyGenerators,
            Error::NoTrack,
            Error::OnlyAudioEffects,
            Error::NoInsert,
        ] {
            assert!(!message(error).is_empty() && !title(error).is_empty());
        }
    }
}
