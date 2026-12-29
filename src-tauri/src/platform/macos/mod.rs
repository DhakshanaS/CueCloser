pub mod audio;
pub mod capture;
pub mod ocr;
pub mod permissions;
pub mod stealth;

pub use audio::MacosAudioCapture;
pub use capture::MacosScreenGrabber;
pub use ocr::MacosOcrEngine;
pub use stealth::MacosStealth;
