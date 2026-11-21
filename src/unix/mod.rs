//! POSIX adapters: the terminal (`tty`), shared memory for tile images (`shm`), locks between peek processes
//! (`lock`) and the herdr socket check (`socket`).
pub mod lock;
pub mod shm;
pub mod socket;
pub mod tty;
