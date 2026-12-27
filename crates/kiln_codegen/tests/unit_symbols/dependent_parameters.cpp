// Function templates with a value for a parameter whose type depends on
// another parameter, or with an empty pack of values.
namespace std {
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
}
enum E { e0, e1 = 5 };
enum class S : unsigned char { s0 = 3, s1 = 200 };
struct A {};
struct B { int v; };
template <class T> struct Trait { static constexpr bool value = true; using type = T; };
int global;
int sink(int);

template <class T, T V> int f() { return 1; }
// What follows the arguments names the parameters and the types in them.
template <class T, T V> int late(T *, T) { return 1; }
template <class T, T V, class U, U W> int two(U *, T *) { return 1; }
template <class T, T V, T W = V> int same(T *) { return 1; }
template <class T, std::enable_if_t<Trait<T>::value, S> = S::s1> int scoped(T *, S *) { return 1; }
template <class T, T V> struct C { template <class U, U W, T X> int m(U *, C *) { return 1; } };
template <class T, T V> int deduced(C<T, V> *, T *) { return 1; }

// Guards.
template <class T, typename std::enable_if<sizeof(T) != 0, bool>::type = true>
int guarded(T *, T *) { return 1; }
template <class T, class U, typename std::enable_if<sizeof(T) != 0, bool>::type = true,
          typename std::enable_if<sizeof(U) != 0, int>::type = 3>
int guarded_twice(T *, U *) { return 1; }
template <class T, std::enable_if_t<Trait<T>::value> * = nullptr> int null(T *) { return 1; }
template <class T, std::enable_if_t<Trait<T>::value, int> = 0>
std::enable_if_t<Trait<T>::value, int> result(T *) { return 1; }

// Members of a class template and of a class.
template <class X> struct K {
    template <class T, typename std::enable_if<sizeof(T) != 0, bool>::type = true> K(T *, X *) {}
    template <class T, T V> int m(T *, X *) { return 1; }
    template <X V> static int own(X *) { return 1; }
};
struct M {
    template <class T, T V> int c(T *) const & { static int n = sink(1); return n; }
    template <class T, std::enable_if_t<sizeof(T) != 0, int> = 0> void operator()(T *) {}
};
struct Base {
    template <class T, std::enable_if_t<sizeof(T) != 0, bool> = true> Base(T *) {}
};
struct Derived : Base { using Base::Base; };

// Inside such a function.
template <class T, T V> int locals(int k) {
    static int s = sink(k);
    static thread_local int t = sink(k);
    struct L { int z; int m(T *) { static int q = sink(1); return q + z; } } l{k};
    auto by_type = [](int q) { static int c = sink(q); return c; };
    auto generic = [](auto *p, L *) { return p ? 1 : 0; };
    return s + t + l.m(nullptr) + by_type(k) + generic(&k, &l);
}

// Packs of values.
template <class T, T... V> int pack(T *) { return 1; }
template <int... V> int plain_pack() { return 1; }
template <class T, int... V> int last(T *, T *) { return 1; }

// `static` and explicitly instantiated.
template <class T, T V> static int internal(T *) { return 1; }
template <class T, T V> int instantiated(T *) { return 1; }
template int instantiated<int, 4>(int *);
template <class T, T V> int specialized(T *) { return 1; }
template <> int specialized<int, 3>(int *) { return 2; }

// Values that are no integers.
template <class T, T *P> int object() { return 1; }
template <class T, T &R> int reference(T *) { return 1; }
template <class T, class C, T C::*P> int member(T *, C *) { return 1; }
template <class T, T (*F)(int)> int function(E *) { return 1; }
struct P { int v; void m(int); int c() const; };
void P::m(int) {}
int P::c() const { return v; }
namespace n {
int inner;
template <class T> T variable = T();
template int variable<int>;
struct Q { static void call(int); };
void Q::call(int) {}
}
void callee(int) {}

// Beside an ABI tag, also one that only the parameter's type has.
namespace tags {
inline namespace [[gnu::abi_tag("x")]] v1 { struct T { int v; }; }
struct [[gnu::abi_tag("y")]] Y { int v; };
template <class A, class R> struct First { using type = A; };
template <class A, typename First<bool, A>::type = true> int guard(A *) { return 1; }
template <class A, typename First<T, A>::type * = nullptr> int null(A *, T *) { return 1; }
template <class A, typename First<T, A>::type * = nullptr> T result(A *) { return {}; }
template <class A, typename First<Y, A>::type * = nullptr> Y local(A *) {
    static Y y; static int n = sink(1); y.v += n; return y;
}
template <class A, typename First<Y, A>::type * = nullptr> int two_locals(Y *, A *) {
    static Y y; static int n = sink(1); return y.v + n;
}
template <class A, A V> int only_local() { static Y y; static int n = sink(1); return y.v + n; }
template <class A> struct K { template <class B, typename First<bool, B>::type = true> K(B *) {} };
int use(int k, T *t, Y *y) {
    guard(t); guard(y); null(t, t); null(&k, t); null(y, t); result(t); result(&k);
    local(t); local(y); local(&k); two_locals(y, &k); two_locals(y, y); only_local<int, 3>();
    K<Y> of_int(&k); K<int> of_y(y);
    return 0;
}
}

int *a_pointer;
int P::*a_member;
double a_double;

int use(int k, A *a, B *b, E *e, S *s) {
    f<int, 4>(); f<int, -4>(); f<E, e1>(); f<S, S::s1>(); f<bool, true>(); f<bool, false>();
    f<unsigned long, 7>(); f<char, 'x'>(); f<long long, -9>(); f<const int, 3>(); f<const E, e1>();
    f<signed char, -1>(); f<char16_t, 1>(); f<__int128, 7>(); f<double, 1.5>(); f<int *, &global>();
    late<int, 3>(&k, k); late<E, e1>(e, e0);
    two<E, e1, int, 2>(&k, e); two<E, e1, E, e0>(e, e); same<E, e1>(e); scoped(b, s);
    C<int, 3> c; c.m<E, e1, 4>(e, &c); deduced(&c, &k); C<E, e1> d; deduced(&d, e);
    guarded(a, a); guarded_twice(a, b); null(b); result(b);
    K<A> ka(b, a); K<B> kb(a, b); ka.m<int, 5>(&k, a); ka.m<E, e1>(e, a); K<E>::own<e1>(e);
    M m; m.c<int, 3>(&k); m(b); Derived derived(b);
    locals<int, 6>(k); locals<E, e1>(k);
    pack<int>(&k); pack<int, 1, 2>(&k); pack<E, e1, e0>(e); plain_pack<>(); plain_pack<1>(); last(b, b);
    internal<int, 3>(&k); instantiated<int, 3>(&k); specialized<int, 3>(&k); specialized<E, e1>(e);
    f<int *, nullptr>(); f<int *, &n::inner>(); f<int *, &n::variable<int>>(); f<int &, global>();
    f<void (*)(int), callee>(); f<void (&)(int), callee>(); f<void (*)(int), n::Q::call>();
    f<int P::*, &P::v>(); f<int P::*, nullptr>(); f<void (P::*)(int), &P::m>(); f<int (P::*)() const, &P::c>();
    f<float, 2.5f>(); f<double, -0.0>(); late<int *, &global>(&a_pointer, a_pointer);
    late<int P::*, &P::v>(&a_member, a_member); late<double, 1.5>(&a_double, 1);
    reference<int, global>(&k); member<int, P, &P::v>(&k, nullptr); member<int, P, nullptr>(&k, nullptr);
    function<void, callee>(e); pack<int *, &global, nullptr>(&a_pointer); pack<double, 1.5, 2.5>(&a_double);
    return object<int, &global>() + object<int, nullptr>();
}
