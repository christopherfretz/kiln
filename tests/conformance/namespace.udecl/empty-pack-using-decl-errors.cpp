// [namespace.udecl], [temp.variadic] (WP-4920):
// Referencing a name whose definition-time found set consisted solely of
// pack-expanded using-declaration(s) that instantiate to an empty pack
// diagnoses `[member] using declaration '<name>' instantiates to an empty pack`
// (matching clang 19 and 22), while a non-empty pack whose base lacks the
// member still reports `no member named` / `use of undeclared identifier`.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 45:30 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 48:15 note "in instantiation of static data member 'X<>::w' requested here"
//@ diag: 52:34 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 55:16 note "in instantiation of static data member 'XQ<>::w' requested here"
//@ diag: 60:35 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 69:15 note "in instantiation of member function 'XM<>::call_dot' requested here"
//@ diag: 61:39 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 69:31 note "in instantiation of member function 'XM<>::call_arrow' requested here"
//@ diag: 62:36 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 69:50 note "in instantiation of member function 'XM<>::call_this' requested here"
//@ diag: 63:44 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 70:15 note "in instantiation of member function 'XM<>::call_tpl' requested here"
//@ diag: 64:36 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 70:30 note "in instantiation of member function 'XM<>::call_impl' requested here"
//@ diag: 65:28 error "member using declaration 'operator()' instantiates to an empty pack"
//@ diag: 70:46 note "in instantiation of member function 'XM<>::call_op' requested here"
//@ diag: 77:34 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 81:26 note "in instantiation of static data member 'Outer<>::Inner::w' requested here"
//@ diag: 78:26 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 82:27 note "in instantiation of member function 'Outer<>::Inner::g' requested here"
//@ diag: 86:38 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 89:10 note "in instantiation of template class 'XTrail<>' requested here"
//@ diag: 89:21 error "no member named 'f' in 'XTrail<>'"
//@ diag: 93:15 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 91:30 note "in instantiation of default member initializer 'XDmi<>::dmi' requested here"
//@ diag: 95:8 note "in evaluation of exception specification for 'XDmi<>::XDmi' needed here"
//@ diag: 98:69 error " using declaration 'A' instantiates to an empty pack"
//@ diag: 99:10 note "in instantiation of function template specialization 'block_empty<>' requested here"
//@ diag: 103:15 error "no member named 'fn' in 'Bad'"
//@ diag: 106:10 note "in instantiation of template class 'XBad<Bad>' requested here"
//@ diag: 104:30 error "use of undeclared identifier 'fn'"
//@ diag: 106:21 note "in instantiation of static data member 'XBad<Bad>::w' requested here"

template<class... Ms> struct X : Ms... {
    using Ms::fn...;
    static constexpr int w = fn(0);
    static constexpr int fn(int) { return 8; }
};
int v1 = X<>::w;

template<class... Ms> struct XQ : Ms... {
    using Ms::fn...;
    static constexpr int w = XQ::fn(0);
    static constexpr int fn(int) { return 8; }
};
int v2 = XQ<>::w;

template<class... Ms> struct XM : Ms... {
    using Ms::fn...;
    using Ms::operator()...;
    int call_dot(XM x) { return x.fn(0); }
    int call_arrow(XM* p) { return p->fn(0); }
    int call_this() { return this->fn(0); }
    int call_tpl() { return this->template fn<int>(0); }
    int call_impl() const { return fn(0); }
    int call_op() { return operator()(0); }
};
int test_members() {
    XM<> x;
    int a = x.call_dot(x) + x.call_arrow(&x) + x.call_this();
    int b = x.call_tpl() + x.call_impl() + x.call_op();
    return a + b;
}

template<class... Ms> struct Outer : Ms... {
    using Ms::fn...;
    struct Inner {
        static constexpr int w = fn(0);
        int g() { return fn(0); }
    };
};
int v3 = Outer<>::Inner::w;
int v4 = Outer<>::Inner{}.g();

template<class... Ms> struct XTrail : Ms... {
    using Ms::fn...;
    auto f() const -> decltype(this->fn(0));
    int fn(int) const { return 8; }
};
int v5 = XTrail<>{}.f();

template<class... Ms> struct XDmi : Ms... {
    using Ms::fn...;
    int dmi = fn(0);
};
XDmi<> xdmi;

template<class T> struct E { enum { A = sizeof(T) }; };
template<class... Ts> int block_empty() { using E<Ts>::A...; return A; }
int v6 = block_empty<>();

struct Bad {};
template<class... Ms> struct XBad : Ms... {
    using Ms::fn...;
    static constexpr int w = fn(0);
};
int v7 = XBad<Bad>::w;
