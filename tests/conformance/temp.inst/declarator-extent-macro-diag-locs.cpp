// [temp.inst], [dcl.decl]: diagnostic locations and error counts for repeated
// macro-spelled dependent names under expansion-order scopes (alias
// declarations, static member initializers, trailing return types, member
// function parameters with default arguments, base-specifiers, and default
// template arguments) match clang 19/22 (WP-4477).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 58:23 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 85:14 note "in instantiation of template class 'AliasM<Priv>' requested here"
//@ diag: 53:12 note "declared private here"
//@ diag: 58:27 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 53:12 note "declared private here"
//@ diag: 63:42 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 86:25 note "in instantiation of static data member 'InitM<Priv>::v' requested here"
//@ diag: 53:12 note "declared private here"
//@ diag: 63:55 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 53:12 note "declared private here"
//@ diag: 68:12 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 87:14 note "in instantiation of template class 'TrailM<Priv>' requested here"
//@ diag: 53:12 note "declared private here"
//@ diag: 68:19 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 53:12 note "declared private here"
//@ diag: 69:5 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 53:12 note "declared private here"
//@ diag: 74:12 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 88:12 note "in instantiation of template class 'DefM<Priv>' requested here"
//@ diag: 53:12 note "declared private here"
//@ diag: 74:16 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 53:12 note "declared private here"
//@ diag: 78:16 error "'X' is a private member of 'Priv'"
//@ diag: 49:16 note "expanded from macro 'BTY'"
//@ diag: 89:13 note "in instantiation of template class 'BaseM<Priv>' requested here"
//@ diag: 53:12 note "declared private here"
//@ diag: 80:30 error "'X' is a private member of 'Priv'"
//@ diag: 48:24 note "expanded from macro 'TY'"
//@ diag: 90:1 note "in instantiation of default argument for 'DefArgM<Priv>' required here"
//@ diag: 53:12 note "declared private here"
#define TY typename T::X
#define BTY T::X

struct Priv {
private:
    struct X {};
};

template <class T>
struct AliasM {
    using B = void(*)(TY, TY);
};

template <class T>
struct InitM {
    static constexpr unsigned v = sizeof(TY) + sizeof(TY);
};

template <class T>
struct TrailM {
    auto g(TY) -> TY;
    TY h();
};

template <class T>
struct DefM {
    void f(TY, TY = {});
};

template <class T>
struct BaseM : BTY {};

template <class T, class U = TY>
struct DefArgM {
    U u;
};

AliasM<Priv> e02;
auto e03 = InitM<Priv>::v;
TrailM<Priv> e04;
DefM<Priv> e05;
BaseM<Priv> e06;
DefArgM<Priv> e07;
