// [namespace.udecl], [temp.variadic] (WP-4920):
// Referencing a name whose definition-time found set consisted solely of
// pack-expanded using-declaration(s) that instantiate to an empty pack
// diagnoses `[member] using declaration '<name>' instantiates to an empty pack`
// (matching clang 19 and 22), while a non-empty pack whose base lacks the
// member still reports `no member named` / `use of undeclared identifier`.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20 -ferror-limit=0
//@ diag: 66:30 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 69:15 note "in instantiation of static data member 'X<>::w' requested here"
//@ diag: 73:34 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 76:16 note "in instantiation of static data member 'XQ<>::w' requested here"
//@ diag: 98:34 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 102:26 note "in instantiation of static data member 'Outer<>::Inner::w' requested here"
//@ diag: 107:38 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 110:10 note "in instantiation of template class 'XTrail<>' requested here"
//@ diag: 110:21 error "no member named 'f' in 'XTrail<>'"
//@ diag: 114:15 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 112:30 note "in instantiation of default member initializer 'XDmi<>::dmi' requested here"
//@ diag: 116:8 note "in evaluation of exception specification for 'XDmi<>::XDmi' needed here"
//@ diag: 124:15 error "no member named 'fn' in 'Bad'"
//@ diag: 127:10 note "in instantiation of template class 'XBad<Bad>' requested here"
//@ diag: 125:30 error "use of undeclared identifier 'fn'"
//@ diag: 127:21 note "in instantiation of static data member 'XBad<Bad>::w' requested here"
//@ diag: 138:37 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 140:17 note "in instantiation of static data member 'XTy<>::w' requested here"
//@ diag: 144:52 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 146:19 note "in instantiation of static data member 'XTyQ<>::w' requested here"
//@ diag: 157:5 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 159:8 note "in instantiation of template class 'XTyF<>' requested here"
//@ diag: 163:17 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 166:8 note "in instantiation of template class 'XTyT<>' requested here"
//@ diag: 164:25 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 171:41 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 175:28 note "in instantiation of static data member 'XTyOut<>::Inner::w' requested here"
//@ diag: 81:35 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 90:15 note "in instantiation of member function 'XM<>::call_dot' requested here"
//@ diag: 82:39 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 90:31 note "in instantiation of member function 'XM<>::call_arrow' requested here"
//@ diag: 83:36 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 90:50 note "in instantiation of member function 'XM<>::call_this' requested here"
//@ diag: 84:44 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 91:15 note "in instantiation of member function 'XM<>::call_tpl' requested here"
//@ diag: 85:36 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 91:30 note "in instantiation of member function 'XM<>::call_impl' requested here"
//@ diag: 86:28 error "member using declaration 'operator()' instantiates to an empty pack"
//@ diag: 91:46 note "in instantiation of member function 'XM<>::call_op' requested here"
//@ diag: 99:26 error "member using declaration 'fn' instantiates to an empty pack"
//@ diag: 103:27 note "in instantiation of member function 'Outer<>::Inner::g' requested here"
//@ diag: 119:69 error " using declaration 'A' instantiates to an empty pack"
//@ diag: 120:10 note "in instantiation of function template specialization 'block_empty<>' requested here"
//@ diag: 131:29 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 134:21 note "in instantiation of member function 'XStatic<>::s' requested here"
//@ diag: 132:39 error " using declaration 'fn' instantiates to an empty pack"
//@ diag: 134:38 note "in instantiation of member function 'XStatic<>::sq' requested here"
//@ diag: 150:37 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 153:19 note "in instantiation of member function 'XTyM<>::sf' requested here"
//@ diag: 151:30 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 153:35 note "in instantiation of member function 'XTyM<>::mf' requested here"
//@ diag: 172:33 error "member using declaration 'type' instantiates to an empty pack"
//@ diag: 175:50 note "in instantiation of member function 'XTyOut<>::Inner::g' requested here"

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

template<class... Ms> struct XStatic : Ms... {
    using Ms::fn...;
    static int s() { return fn(0); }
    static int sq() { return XStatic::fn(0); }
};
int v8 = XStatic<>::s() + XStatic<>::sq();

template<class... Ms> struct XTy : Ms... {
    using typename Ms::type...;
    static constexpr int w = sizeof(type);
};
int v9 = XTy<>::w;

template<class... Ms> struct XTyQ : Ms... {
    using typename Ms::type...;
    static constexpr int w = sizeof(typename XTyQ::type);
};
int v10 = XTyQ<>::w;

template<class... Ms> struct XTyM : Ms... {
    using typename Ms::type...;
    static int sf() { return sizeof(type); }
    int mf() { return sizeof(type); }
};
int v11 = XTyM<>::sf() + XTyM<>{}.mf();

template<class... Ms> struct XTyF : Ms... {
    using typename Ms::type...;
    type field;
};
XTyF<> v12;

template<class... Ms> struct XTyT : Ms... {
    using typename Ms::type...;
    auto f() -> type;
    static auto sf() -> type;
};
XTyT<> v13;

template<class... Ms> struct XTyOut : Ms... {
    using typename Ms::type...;
    struct Inner {
        static constexpr int w = sizeof(type);
        int g() { return sizeof(type); }
    };
};
int v14 = XTyOut<>::Inner::w + XTyOut<>::Inner{}.g();
