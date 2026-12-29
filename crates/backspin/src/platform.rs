//! The door of the WebAssembly module: bytes in, bytes out.
//!
//! ```text
//! host: at = backspin_room(len), writes the message there, calls backspin_handle(len)
//! add-on: returns the place and the length of its answers, high and low half of a u64;
//!         they stay there until the next call
//! ```
//!
//! `ask` is the way out: the host reads the question and leaves its answer in room it asked the
//! add-on for.

#[cfg(target_arch = "wasm32")]
pub use door::{handle, room};

/// Makes the struct the add-on of this package.
#[macro_export]
macro_rules! export {
    ($addon:ty) => {
        /// For `backspin test` and the tests of this package.
        #[doc(hidden)]
        pub type TheAddon = $addon;

        #[cfg(target_arch = "wasm32")]
        const _: () = {
            #[unsafe(no_mangle)]
            extern "C" fn backspin_room(len: usize) -> *mut u8 {
                $crate::platform::room(len)
            }

            #[unsafe(no_mangle)]
            extern "C" fn backspin_handle(len: usize) -> u64 {
                $crate::platform::handle::<$addon>(env!("CARGO_PKG_NAME"), len)
            }
        };
    };
}

#[cfg(target_arch = "wasm32")]
#[expect(unsafe_code, reason = "the module's memory is the door between the host and the add-on")]
mod door {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use backspin_contract::message::{FromAddon, Level, ToAddon};
    use backspin_contract::op::{Answer, Question};
    use backspin_contract::{decode, encode};

    use crate::Addon;
    use crate::run::{self, program};

    #[link(wasm_import_module = "backspin")]
    unsafe extern "C" {
        /// Answers a question: gives the length of the answer, which stands in room of its own.
        fn ask(question: *const u8, len: usize) -> usize;
    }

    thread_local! {
        /// What the host writes into, for a message and for an answer.
        static ROOM: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static ANSWERS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static IS_RUNNING: Cell<bool> = const { Cell::new(false) };
    }

    /// Room for `len` bytes from the host.
    pub fn room(len: usize) -> *mut u8 {
        ROOM.with(|room| {
            let mut room = room.borrow_mut();
            room.clear();
            room.resize(len, 0);
            room.as_mut_ptr()
        })
    }

    fn take_room() -> Vec<u8> {
        ROOM.with(|room| std::mem::take(&mut *room.borrow_mut()))
    }

    fn asked(question: Question) -> Answer {
        let bytes = encode(&question);
        // SAFETY: the host reads `bytes.len()` bytes at the pointer and nothing after the call.
        unsafe { ask(bytes.as_ptr(), bytes.len()) };
        decode(&take_room()).unwrap_or_else(|error| {
            run::log(Level::Error, format!("Backspin's answer cannot be read: {error}"));
            question.unanswered()
        })
    }

    /// The last words of an add-on that stops itself, which the host reads: the place in its code first.
    #[expect(clippy::print_stderr, reason = "the host keeps what is said there for the log")]
    fn panicked(info: &std::panic::PanicHookInfo<'_>) {
        let text = info.payload_as_str().unwrap_or("it panicked");
        match info.location() {
            Some(at) => eprintln!("{}:{}: {text}", at.file().replace('\\', "/"), at.line()),
            None => eprintln!("{text}"),
        }
    }

    /// Takes the message in the room; see the module.
    pub fn handle<T: Addon>(id: &str, len: usize) -> u64 {
        let mut message = take_room();
        message.truncate(len);
        if !IS_RUNNING.replace(true) {
            std::panic::set_hook(Box::new(panicked));
            program::begin::<T>(id, Rc::new(asked));
        }
        let answers = match decode::<ToAddon>(&message) {
            Ok(message) => run::handle(message),
            Err(error) => {
                vec![FromAddon::Log { level: Level::Error, text: error.to_string() }]
            }
        };
        ANSWERS.with(|own| {
            let mut own = own.borrow_mut();
            *own = encode(&answers);
            ((own.as_ptr() as u64) << 32) | own.len() as u64
        })
    }
}
