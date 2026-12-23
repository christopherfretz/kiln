//@ expect: compile-pass
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression -Wno-unused-value
// WP-5656: an evaluated `typeid` in an array bound captures, whatever
// unevaluated operand the bound's type is written in; `sizeof` of it does not.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
struct N { int m; };
P &g(int);
N &ng(int);
struct D : P {
    P mem;
    void f(int n, P &r) {
        auto a = [&] { decltype(static_cast<int (*)[(true || &typeid(g(n)))]>(nullptr)) p; (void)p; };
        auto b = [=] { decltype(static_cast<int (*)[(true || &typeid(g(n)))]>(nullptr)) p; (void)p; };
        auto c = [&] { decltype(static_cast<int (*)[(true || &typeid(r))]>(nullptr)) p; (void)p; };
        auto d = [&] { decltype(static_cast<int (*)[(true || &typeid(mem))]>(nullptr)) p; (void)p; };
        auto e = [&] { (void)sizeof(int(true || &typeid(g(n)))); };
        auto h = [&] { decltype(static_cast<int (*)[(true || &typeid(ng(n)))]>(nullptr)) p; (void)p; };
        static_assert(sizeof(a) == sizeof(void *));
        static_assert(sizeof(b) == sizeof(int));
        static_assert(sizeof(c) == sizeof(void *));
        static_assert(sizeof(d) == sizeof(void *));
        static_assert(sizeof(e) == 1);
        static_assert(sizeof(h) == 1);
        a(), b(), c(), d(), e(), h();
    }
};
