use medalcraft_core::{
    Error, Result,
    video::{EncoderCapability, HardwareEncoder},
};
#[derive(Default)]
pub struct StubHardwareEncoder;
impl HardwareEncoder for StubHardwareEncoder {
    fn capabilities(&self) -> Result<Vec<EncoderCapability>> {
        Err(Error::NotImplemented("hardware encoder probe"))
    }
}
