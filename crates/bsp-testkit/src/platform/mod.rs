//! The code of the test kit that needs `unsafe`: the global allocator wrapper.
#![expect(unsafe_code, reason = "a GlobalAlloc impl that forwards to the system allocator")]

pub(crate) mod counting_alloc;
