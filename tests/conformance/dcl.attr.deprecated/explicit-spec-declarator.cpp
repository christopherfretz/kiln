// [dcl.attr.deprecated]/4, [temp.expl.spec] (WP-4866): delayed deprecation
// diagnostics in the declarator of an out-of-line explicit specialization
// (parameters, qualifier, template arguments, trailing return type, exception
// specification, array bounds, conversion-type-id) are discarded, matching
// clang's `SuppressAccessChecks` around `ParseDeclarator`, while decl-specifier
// return/variable types and function bodies / variable initializers still
// diagnose. Non-specialization out-of-line definitions keep warning on both
// decl-specifiers and declarator unless the declared entity is deprecated.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 84:12 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 85:16 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 86:17 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 87:22 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 88:5 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 89:5 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 90:5 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 91:21 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 91:43 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 93:13 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 94:18 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 95:14 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 96:12 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 97:12 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 98:25 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 100:30 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 106:40 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 108:12 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 112:45 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 115:12 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 118:46 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 122:27 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 127:12 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 128:5 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 129:21 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 131:30 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 132:23 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 132:31 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 133:42 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 136:11 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 137:1 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 142:32 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 143:19 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 154:30 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 154:37 warning "'Old' is deprecated: x"
//@ diag: 81:10 note "'Old' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};

template<class T> struct X {
    void f(Old*);
    void f_fwd(Old*);
    void f_body(Old*);
    void f_depr_body(Old*);
    Old* h();
    Old* h_trail();
    Old* h_depr();
    void f_noexcept(Old*) noexcept(sizeof(Old) > 0);
    int v;
    X(const Old*);
    X& operator=(Old*);
    operator Old*();
    static Old* p;
    static Old* p_depr;
    static int a[sizeof(Old)];
    static unsigned long sz;
    template<class U> void g(Old*, U);
};

// Out-of-line explicit specializations: declarator silent, body/decl-spec still warn.
template<> void X<int>::f(Old*) {}
template<> void X<int>::f_fwd(Old*);
template<> void X<int>::f_body(Old*) { Old local; (void)local; }
template<> [[deprecated]] void X<int>::f_depr_body(Old*) { Old local; (void)local; }
template<> Old* X<int>::h() { return nullptr; }
template<> auto X<int>::h_trail() -> Old* { return nullptr; }
template<> [[deprecated]] Old* X<int>::h_depr() { return nullptr; }
template<> void X<int>::f_noexcept(Old*) noexcept(sizeof(Old) > 0) {}
template<> X<int>::X(const Old*) : v(sizeof(Old)) {}
template<> X<int>& X<int>::operator=(Old*) { return *this; }
template<> X<int>::operator Old*() { return nullptr; }
template<> Old* X<int>::p = nullptr;
template<> Old* X<int>::p_depr __attribute__((deprecated)) = nullptr;
template<> int X<int>::a[sizeof(Old)] = {};
template<> unsigned long X<int>::sz = sizeof(Old);
template<> template<> void X<int>::g<int>(Old*, int) {}

// Free function template explicit specialization.
template<class T> void ff(Old*, T);
template<> void ff<int>(Old*, int) {}

// Member template explicit specialization of a non-template class, and in-class explicit spec.
struct Y {
    void f(Old*);
    Old* h();
    void f_def_depr(Old*);
    [[deprecated]] void f_decl_depr(Old*);
    template<class U> void g(Old*, U);
    template<class U> Old* ig(Old*, U);
    template<> Old* ig<int>(Old*, int) { Old local; (void)local; return nullptr; }
};
template<> void Y::g<int>(Old*, int) {}
void Y::f(Old*) {}
Old* Y::h() { return nullptr; }
[[deprecated]] void Y::f_def_depr(Old*) {}
void Y::f_decl_depr(Old*) {}

// Non-specialization out-of-line member definitions of a class template still warn.
template<class T> void X<T>::f(Old*) {}
template<class T> Old* X<T>::h() { return nullptr; }

// Explicit specialization with deprecated template argument in qualifier.
template<class T> struct Q { void f(T*); };
template<> void Q<Old>::f(Old*) {}

// Explicit specialization in a deprecated class template stays silent in signature and body.
template<class T> struct [[deprecated("cls")]] D { void f(Old*); };
template<> void D<int>::f(Old*) { Old local; (void)local; }

// Explicit instantiation stays silent on signature.
template<class T> struct E { Old* f(Old*) { return nullptr; } };
template Old* E<int>::f(Old*);
