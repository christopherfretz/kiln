// Leading types can reach inherited members through the current instantiation.
//@ written-refs: current-instantiation-inherited-leading-type.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template<int> struct I { int x; };
struct NB { struct In { static constexpr int Q = 4; using type = int; }; };
template<class T> struct C : NB { typename C::In::type a(); I<C::In::Q> c(); };
template<class T> typename C<T>::In::type C<T>::a() { return 0; }
template<class T> I<C<T>::In::Q> C<T>::c() { return {}; }
int run() { C<int> c; return c.a() + c.c().x; }
