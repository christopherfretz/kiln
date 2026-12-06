//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-dependent-canonical-root.refs

template<int> struct Box {};
struct List { static constexpr int size = 4; };
template<int I, class L> using A = Box<I + 1 + L::size>;
template<int M> using U = A<M, List>;
template<int N> using V = A<N, List>;
