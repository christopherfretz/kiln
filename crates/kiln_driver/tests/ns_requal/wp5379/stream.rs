//! D2 refusal twins, [over.match.oper], [ostream.inserters.character].
//! The positive tests use the real standard library. These small system
//! headers let us change one declaration without redefining a library type.
use super::{RUN, Scratch, Want, check, program};

const TYPES: &str = "template<class T> struct char_traits {};
    template<class T, class U> struct basic_ostream {};
    using ostream = basic_ostream<char, char_traits<char>>;";
const INSERT: &str = "template<class = void> ostream& operator<<(ostream&, const char*);";
const OS: &str = "extern std::ostream os;";

fn rejected(before: &str, system: &str, after: &str, op: &str) {
    let dir = Scratch::new();
    let file = dir.write("stream.hpp", &format!("#pragma GCC system_header\n{system}\n"));
    let decls = format!("{before}\n#include \"{}\"\n{after}", file.display());
    let body = format!("(os {op} #expr, (expr))");
    check(&program(&decls, &body, RUN), Want::Unknown);
}

fn header(types: &str, insertion: &str) -> String {
    format!("namespace std {{ {types} {insertion} }}")
}

#[test]
fn selected_inserter_needs_the_standard_signature() {
    for replacement in [
        "ostream& operator<<(ostream&, const char*);",
        "template<class = void> int operator<<(ostream&, const char*);",
        "template<class = void> constexpr ostream& operator<<(ostream&, const char*);",
        "template<class = void> ostream& operator<<(ostream&, const void*);",
        "template<class = void> ostream operator<<(ostream, const char*);",
    ] {
        rejected("", &header(TYPES, replacement), OS, "<<");
    }
    let special = format!("{INSERT} template<> ostream& operator<< <void>(ostream&, const char*);");
    rejected("", &header(TYPES, &special), OS, "<<");
    rejected("", &header(TYPES, &INSERT.replace("<<", ">>")), OS, ">>");
    let member = TYPES
        .replace("basic_ostream {}", "basic_ostream { basic_ostream& operator<<(const char*); }");
    rejected("", &header(&member, ""), OS, "<<");
}

#[test]
fn stream_and_traits_must_be_the_standard_specializations() {
    for types in [
        TYPES.replace("basic_ostream", "other_stream"),
        TYPES.replace("char_traits", "other_traits"),
        TYPES.replace("char_traits<char>", "char_traits<int>"),
    ] {
        rejected("", &header(&types, INSERT), OS, "<<");
    }
    // The selected function alone is in a system header.
    rejected(&header(TYPES, ""), &header("", INSERT), OS, "<<");
    let proxy = "using namespace std; struct Proxy { operator std::ostream&(); }; extern Proxy os;";
    rejected("", &header(TYPES, INSERT), proxy, "<<");
}

// The current bound (15) rejects these candidates; the edited bound (21)
// would make them viable. Check provenance even when they lose.
#[test]
fn losing_candidates_need_system_spelling_and_expansion_in_std() {
    const CANDIDATE: &str = "template<unsigned long N> requires (N == 21)
        std::ostream& operator<<(std::ostream&, const char(&)[N]);";
    let standard = header(TYPES, INSERT);
    let other = format!("{standard}\nnamespace other {{ {CANDIDATE} }}");
    rejected("", &other, &format!("using namespace other; {OS}"), "<<");

    let macro_decl = header("", &CANDIDATE.replace("operator<<", "INSERT_NAME"));
    let macro_def = "#define INSERT_NAME operator<<";
    rejected(macro_def, &format!("{standard}\n{macro_decl}"), OS, "<<");
    rejected("", &format!("{standard}\n{macro_def}"), &format!("{macro_decl}\n{OS}"), "<<");
}

#[test]
fn losing_member_and_hidden_friend_still_count() {
    for candidate in
        ["int operator<<(const char(&)[N]);", "friend int operator<<(Sink&, const char(&)[N]);"]
    {
        let sink = format!(
            "struct Sink : std::ostream {{
               template<unsigned long N> requires (N == 21) {candidate}
             }}; extern Sink os;"
        );
        rejected("", &header(TYPES, INSERT), &sink, "<<");
    }
}

// A non-inline namespace under std is permitted for losing candidates,
// but never for the selected inserter ([namespace.def], [over.match.oper]).
#[test]
fn selected_inserter_is_not_in_an_implementation_namespace() {
    let sys = header(TYPES, &format!("namespace impl {{ {INSERT} }}"));
    rejected("", &sys, &format!("using namespace std::impl; {OS}"), "<<");
}

#[test]
fn stream_character_and_declaration_context_are_independent() {
    // Keep char_traits<char> fixed while changing only the first argument.
    let wide = TYPES.replace("basic_ostream<char,", "basic_ostream<wchar_t,");
    rejected("", &header(&wide, INSERT), OS, "<<");

    // Both records have the right names and system provenance. Neither a
    // class nor an ordinary nested namespace is an inline namespace of std.
    for wrapper in ["struct Holder", "namespace Holder"] {
        let nested = format!("{wrapper} {{ {TYPES} }}; using ostream = Holder::ostream;");
        rejected("", &header(&nested, INSERT), &format!("using namespace std; {OS}"), "<<");
    }
}

#[test]
fn stream_requires_direct_literal_decay() {
    let dir = Scratch::new();
    let sys = header(TYPES, INSERT);
    let file = dir.write("stream.hpp", &format!("#pragma GCC system_header\n{sys}\n"));
    let decls = format!("#include \"{}\"\n{OS}", file.display());
    check(&program(&decls, "(os << (#expr), (expr))", RUN), Want::Unknown);
}

#[test]
fn stream_receiver_must_be_unqualified_without_a_user_conversion() {
    let qualified = INSERT.replace("ostream&", "const ostream&");
    rejected("", &header(TYPES, &qualified), "extern const std::ostream os;", "<<");

    // A derived lvalue may bind directly. Here a user conversion has to
    // produce the derived lvalue first.
    let proxy = "using namespace std;
        struct Derived : std::ostream {};
        struct Proxy { operator Derived&(); }; extern Proxy os;";
    rejected("", &header(TYPES, INSERT), proxy, "<<");
}
