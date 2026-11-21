//! POSIX adapters: the terminal (`tty`), locks between peek processes (`lock`) and the herdr socket check
//! (`socket`).
pub mod lock;
pub mod socket;
pub mod tty;
