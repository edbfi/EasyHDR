use easyhdr::hdr::{DisplayId, DisplayState, Displays, HdrControl, HdrError};

/// An HDR display that does not exist: every switch succeeds and touches no hardware
#[derive(Default)]
pub struct ImaginaryDisplay {
    hdr_on: bool,
}

impl Displays for ImaginaryDisplay {
    fn refresh(&mut self) -> Result<(), HdrError> {
        Ok(())
    }

    fn states(&self) -> Vec<DisplayState> {
        vec![DisplayState {
            id: DisplayId::default(),
            name: "Display 1".to_string(),
            resolution: None,
            supports_hdr: true,
            hdr_on: Some(self.hdr_on),
        }]
    }
}

impl HdrControl for ImaginaryDisplay {
    fn set_hdr(&mut self, enable: bool) -> Result<(), HdrError> {
        self.hdr_on = enable;
        Ok(())
    }
}
