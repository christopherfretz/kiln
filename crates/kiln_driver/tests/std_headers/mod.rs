//! The standard headers, for tests that compile all of them in one unit.

use std::path::Path;

/// The headers of the C++ standard library and of the C library.
pub const STD_HEADERS: &[&str] = &[
    "algorithm",
    "any",
    "array",
    "atomic",
    "barrier",
    "bit",
    "bitset",
    "cassert",
    "cctype",
    "cerrno",
    "cfenv",
    "cfloat",
    "charconv",
    "chrono",
    "cinttypes",
    "climits",
    "clocale",
    "cmath",
    "codecvt",
    "compare",
    "complex",
    "concepts",
    "condition_variable",
    "contracts",
    "coroutine",
    "csetjmp",
    "csignal",
    "cstdarg",
    "cstddef",
    "cstdint",
    "cstdio",
    "cstdlib",
    "cstring",
    "ctime",
    "cuchar",
    "cwchar",
    "cwctype",
    "debugging",
    "deque",
    "exception",
    "expected",
    "filesystem",
    "flat_map",
    "flat_set",
    "format",
    "forward_list",
    "fstream",
    "functional",
    "future",
    "generator",
    "hazard_pointer",
    "hive",
    "initializer_list",
    "inplace_vector",
    "iomanip",
    "ios",
    "iosfwd",
    "iostream",
    "istream",
    "iterator",
    "latch",
    "limits",
    "linalg",
    "list",
    "locale",
    "map",
    "mdspan",
    "memory",
    "memory_resource",
    "meta",
    "mutex",
    "new",
    "numbers",
    "numeric",
    "optional",
    "ostream",
    "print",
    "queue",
    "random",
    "ranges",
    "ratio",
    "rcu",
    "regex",
    "scoped_allocator",
    "semaphore",
    "set",
    "shared_mutex",
    "simd",
    "source_location",
    "span",
    "spanstream",
    "sstream",
    "stack",
    "stacktrace",
    "stdexcept",
    "stdfloat",
    "stop_token",
    "streambuf",
    "string",
    "string_view",
    "strstream",
    "syncstream",
    "system_error",
    "text_encoding",
    "thread",
    "tuple",
    "type_traits",
    "typeindex",
    "typeinfo",
    "unordered_map",
    "unordered_set",
    "utility",
    "valarray",
    "variant",
    "vector",
    "version",
];

/// The text of a unit that includes each of [`STD_HEADERS`] that the library
/// has.
pub fn every_header() -> String {
    let mut src = String::new();
    for h in STD_HEADERS {
        src.extend(["#if __has_include(<", h, ">)\n#include <", h, ">\n#endif\n"]);
    }
    src
}

/// The `-stdlib=` flags of the installed libraries.
pub fn libraries() -> Vec<&'static str> {
    let mut libs = vec!["-stdlib=libstdc++"];
    if Path::new("/usr/include/c++/v1/type_traits").is_file() {
        libs.push("-stdlib=libc++");
    } else {
        eprintln!("skipped -stdlib=libc++: not installed");
    }
    libs
}
