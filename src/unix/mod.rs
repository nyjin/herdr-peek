//! POSIX adapters: the terminal (`tty`), shared memory for tile images (`shm`), locks between peek processes
//! (`lock`), the herdr socket check (`socket`) and copying text as OSC 52 through the pane (`osc52`).
pub mod lock;
pub mod osc52;
pub mod shm;
pub mod socket;
pub mod tty;
