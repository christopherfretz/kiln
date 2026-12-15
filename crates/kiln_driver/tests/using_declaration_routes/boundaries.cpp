namespace A {
template<class T> constexpr int block_pick(T*) { return 1; }
constexpr int pick(int) { return 1; }
}
namespace B {
using A::block_pick;
using A::pick;
}
namespace A {
constexpr int block_pick(long) { return 2; }
constexpr int pick(long) { return 2; }
}
namespace C {
using A::block_pick;
using A::pick;
}
namespace lsite {
extern "C++" { using B::block_pick; using C::block_pick; }
template<class T> constexpr int call(T t) { return block_pick(t); }
inline int instantiate() { return call((int*)nullptr); }
}
namespace msite {
extern "C++" { using B::block_pick; }
using C::block_pick;
template<class T> constexpr int call(T t) { return block_pick((t)); }
inline int instantiate() { return call((int*)nullptr); }
}
namespace M { using B::pick; using C::pick; }
namespace site2 {
using M::pick;
template<class T> constexpr int call(T t) { return pick(t); }
template<class T> constexpr int qcall(T t) { return M::pick(t); }
inline int instantiate() { return call(1) + qcall(1); }
}
namespace site3 {
using M::pick;
using A::pick;
template<class T> constexpr int call(T t) { return pick((t)); }
inline int instantiate() { return call(1); }
}
namespace P { using B::pick; }
namespace Q { using C::pick; }
namespace first_hop {
using P::pick;
using Q::pick;
template<class T> constexpr int call(T t) { return pick(((t))); }
inline int instantiate() { return call(1); }
}
namespace reopened { using B::pick; }
namespace reopened {
using C::pick;
template<class T> constexpr int call(T t) { return pick(T(t)); }
inline int instantiate() { return call(1); }
}
namespace Assoc { struct T {}; }
namespace E { constexpr int h(Assoc::T) { return 5; } }
namespace B2 { using E::h; }
namespace C2 { using E::h; }
namespace Assoc { using B2::h; using C2::h; }
namespace other {
template<class T> constexpr int adl(T t) { return h(t); }
inline int instantiate() { return adl(Assoc::T{}); }
}
