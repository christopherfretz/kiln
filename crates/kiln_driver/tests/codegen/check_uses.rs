//! [temp.inst], [class.temporary]. For an undefined B, the use marks
//! must give the same answer before and during object generation.

use super::{Command, HEADER, kiln_in, scratch, text};

fn compare(src: &str, accepted: bool) {
    let dir = scratch("check-uses");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |mode| kiln_in(&dir, &[level, "-std=gnu++23", mode, "t.cpp"]);
        let syntax = run("-fsyntax-only");
        let object = run("-c");
        let diag = text(&syntax.stderr);
        assert_eq!(syntax.status.code(), Some(i32::from(!accepted)), "{level}: {src}\n{diag}");
        assert_eq!(object.status, syntax.status, "{level}: {src}\n{}", text(&object.stderr));
        assert_eq!(text(&object.stderr), diag, "{level}: {src}");
        if accepted {
            let nm = Command::new("nm").args(["-C", "t.o"]).current_dir(&dir).output().unwrap();
            assert!(nm.status.success(), "{}", text(&nm.stderr));
            let names = text(&nm.stdout);
            for symbol in ["D<B>::operator()", "U<B>::~U()", "G<char>::gf("] {
                assert!(!names.contains(symbol), "{level}: {src}\n{names}");
            }
        } else {
            assert!(
                diag.contains("invalid application of 'sizeof' to an incomplete type 'B'"),
                "{src}\n{diag}"
            );
            assert!(!dir.join("t.o").exists());
        }
    }
}

#[test]
fn no_symbol_needs_the_check() {
    for after in [
        "",
        "template<class T> void t() { U<B> u; }",
        "struct S { U<B> m = nullptr; };",
        "template<class X> void t() { U<B>* p = new U<B>; (void)p; } void h() { t<int>(); }",
        "void g(U<B> x) {}",
        "template<class T> struct S { void f(U<B> b = nullptr); }; S<int> s;",
        "U<B> mk(); template<class X> void t() { const U<B>& r = mk(); }",
        "struct V { U<B> m; virtual ~V() = default; };",
        "template<class X> void t() { using T = decltype(U<B>()); (void)sizeof(U<B>); }
void h() { t<int>(); }",
        "struct S { U<B> m = nullptr; S(); };",
        "template<class X> struct K { ~K() { U<B> u; } }; K<int>* q;",
    ] {
        compare(&format!("{HEADER}\n{after}"), true);
    }
}

#[test]
fn a_temporary_or_subobject_requires_the_check() {
    for after in [
        "U<B> mk(); template<class X> void t() { auto&& r = mk(); } void h() { t<int>(); }",
        "U<B> mk();
template<class X> int t() { if (mk().p) return 1; return 0; }
int h() { return t<int>(); }",
        "struct RV { U<B> a[1]; U<B>* begin(); U<B>* end(); }; RV mrv();
template<class X> void t() { for (auto&& e : mrv()) { (void)e; } }
void h() { t<int>(); }",
        "struct P { U<B> a; int b; }; P mp();
template<class X> int t() { auto&& [a, b] = mp(); return b; }
int h() { return t<int>(); }",
        "template<class X> int t() { auto l = [u = U<B>()] { return 1; }; return l(); }
int h() { return t<int>(); }",
        "#include <coroutine>
struct Tk { struct promise_type {
Tk get_return_object() { return {}; }
std::suspend_never initial_suspend() noexcept { return {}; }
std::suspend_never final_suspend() noexcept { return {}; }
void return_void() {} void unhandled_exception() {} }; };
U<B> mk();
template<class X> Tk t() { auto&& r = mk(); co_return; }
void h() { t<int>(); }",
        "template<class X> void t() { throw U<B>(); } void h() { t<int>(); }",
        "template<class X> void t() { try { } catch (U<B> e) { } } void h() { t<int>(); }",
        "template<class X> void t() { U<B> a[2]; } void h() { t<int>(); }",
        "struct S { U<B> m = nullptr; }; template<class X> void t() { S s; } void h() { t<int>(); }",
        "struct S { U<B> m; }; template<class X> void t(S* a) { S c(*a); } void h(S* a) { t<int>(a); }",
        "struct V { U<B> m; virtual ~V(); }; V::~V() {}",
        "struct V { U<B> m; virtual ~V() = default; virtual void k(); }; void V::k() {}",
        "#include <initializer_list>
void use(std::initializer_list<U<B>>);
template<class X> void t() { use({U<B>(), nullptr}); }
void h() { t<int>(); }",
    ] {
        compare(&format!("{HEADER}\n{after}"), false);
    }
}

#[test]
fn an_instantiation_or_an_object_requires_the_check() {
    for after in [
        "template struct U<B>;",
        "template<class X> void t() { U<B>* p = new U<B>[2]; (void)p; } void h() { t<int>(); }",
        "template<class X> void t(U<B>* p) { delete p; } void h(U<B>* p) { t<int>(p); }",
        "void g(U<B>); template<class X> void t() { g(U<B>()); } void h() { t<int>(); }",
        "U<B> mk(); template<class X> void t() { mk(); } void h() { t<int>(); }",
        "template<class X> U<B> v; U<B>& h() { return v<int>; }",
        "template<class X> U<B>& t() { static U<B> s; return s; } U<B>& h() { return t<int>(); }",
        "template<class X> U<B>& t() { thread_local U<B> s; return s; } U<B>& h() { return t<int>(); }",
        "template<class X> int t() { auto l = [](auto x) { U<B> u; return (int)sizeof(x); }; return l(1); }
int h() { return t<int>(); }",
        "template<class X> void t() { static_cast<void>(U<B>()); } void h() { t<int>(); }",
        "template<class X> void t() { D<B>()(nullptr); } void h() { t<int>(); }",
        "U<B> mk();
template<class X> void t() { if constexpr (sizeof(X) == 4) { auto&& r = mk(); } }
void h() { t<int>(); }",
        "template<class X> X mk();
template<class X> void t() { auto&& r = mk<X>(); }
void h() { t<U<B>>(); }",
        "struct E : U<B> { }; template<class X> void t() { E e; } void h() { t<int>(); }",
        "void g(U<B> b = nullptr); void h() { g(); }",
        "static_assert((U<B>(nullptr), true));",
        "constexpr int z = (U<B>(nullptr), 1);",
        "extern template struct U<B>;",
        "template<class T> struct W2 { [[gnu::used]] void k() { U<B> u; } }; W2<int> w2;",
        "template<class X> void t(U<B>& a) { a.~U(); } void h(U<B>& a) { t<int>(a); }",
        "template<class X> struct K { U<B> m; }; void h(K<int>* p) { delete p; }",
        "template<class X> struct K { ~K() { U<B> u; } }; void h() { K<int> k; }",
    ] {
        compare(&format!("{HEADER}\n{after}"), false);
    }
}

#[test]
fn the_generic_lambda_uses_its_cleanup_only_when_called() {
    for (result, accepted) in [("0", true), ("l(1)", false)] {
        let src = format!(
            "{HEADER}
template<class T> struct G {{
    static void gf(int*) {{ D<B>()(nullptr); }}
    int k() {{
        auto l = [](auto x) {{ int v [[gnu::cleanup(gf)]] = 0; return v + (int)sizeof(x); }};
        return {result};
    }}
}};
int main() {{ return G<char>().k(); }}"
        );
        compare(&src, accepted);
    }
}

#[test]
fn a_cleanup_can_name_the_check_itself() {
    compare(
        r#"template<class T> struct D2 { static constexpr void chk(int*) { static_assert(sizeof(T) > 0, "incomplete"); } };
template<class T> struct U2 { constexpr U2(decltype(nullptr)) {} constexpr ~U2() { D2<T>::chk(nullptr); } };
struct B;
void f(U2<B> b = nullptr);
template<class T> struct G { int k() {
    auto l = [](auto x) { int v [[gnu::cleanup(D2<B>::chk)]] = 0; return v + (int)sizeof(x); }; return l(1); } }; int main() { return G<char>().k(); }"#,
        false,
    );
}

#[test]
fn an_ifunc_prevents_omission() {
    let after = r#"extern "C" void impl() {}
extern "C" void *res() { return (void*)&impl; }
extern "C" void a() __attribute__((ifunc("res")));"#;
    compare(&format!("{HEADER}\n{after}"), false);
}

#[test]
fn an_inline_referrer_need_not_be_an_instantiation() {
    compare(&format!("{HEADER}\ninline void k() {{ D<B>()(nullptr); }}"), false);
}

#[test]
fn a_virtual_check_cannot_be_omitted() {
    let src = HEADER
        .replace("constexpr void operator()", "virtual constexpr void operator()")
        .replace("D<T>()(p)", "static_cast<D<T>*>(nullptr)->D<T>::operator()(p)");
    compare(&src, false);
}
