// Abi tags the compilers place or copy apart.
#define TAG(x) __attribute__((abi_tag(x)))
int sink(int);
struct TAG("t") X { int v; };
inline namespace TAG("cxx11") c { struct Str { int v; }; }
// A member of a class template, defined outside of it.
template <class... T> struct Many { TAG("m") unsigned long unique(); TAG("m") int in() { return 1; } };
template <class... T> unsigned long Many<T...>::unique() { return 1; }
template <class T> struct One {
    TAG("m") unsigned long unique();
    TAG("m") int in() { return 1; }
    TAG("m") static int s;
    template <class U> TAG("m") int mt(U);
    struct In { TAG("m") int f(); };
};
template <class T> unsigned long One<T>::unique() { return 1; }
template <class T> int One<T>::s = sink(1);
template <class T> template <class U> int One<T>::mt(U) { return 1; }
template <class T> int One<T>::In::f() { return 1; }
// Of a primary template, a partial and an explicit specialization, and of a later declaration.
template <class T> struct TAG("pt") Pt { int g() { return 1; } };
template <class T> struct Pt<T*> { int g() { return 1; } };
template <> struct Pt<char> { int g() { return 1; } };
template <class T> struct Un { int g() { return 1; } };
template <class T> struct TAG("un") Un<T*> { int g() { return 1; } };
template <> struct TAG("un") Un<char> { int g() { return 1; } };
template <class T> struct Holder { template <class U> struct TAG("h") In { int g() { return 1; } }; };
// In the signature of a closure type.
template <class V> V& through(V& v0) { return [](V& v, ...) -> V& { return v; }(v0); }
struct R {
    static inline auto k = [](X& v) -> X& { return v; };
    static inline auto m = [](X) {};
};
inline auto iv = [](X& v) -> X& { return v; };
inline auto ig = [](auto& v) { return v; };
inline Str in(Str s) { return [](Str v) { return v; }(s); }
// Of the type deduced for a return type.
namespace n {
    template <class T> auto made(T) { return X(); }
    struct D { template <class T> auto made(T) { return Str(); } };
}
struct B { B(X) {} B(Str*) {} };
struct Inheriting : B { using B::B; };
int partial(Pt<int*>, Un<int*>, Un<char>, Pt<char>) { return 1; }
void use() {
    Pt<int>().g(); Pt<int*>().g(); Pt<char>().g(); Un<int>().g(); Un<int*>().g(); Un<char>().g();
    Holder<int>::In<char>().g();
    Many<int, char> l; l.unique(); l.in(); One<int> o; o.unique(); o.in(); One<int>::s++; o.mt('c');
    One<int>::In().f(); Str t{}; through(t); X x{}; through(x); R::k(x); R::m(x); iv(x); ig(x);
    in(t); n::made(1); n::D().made(1); Inheriting i(x); Inheriting j(&t);
}
