#pragma once
extern "C" [[noreturn]] void _Exit(int);
inline int made, gone;
struct P { int id; P(int n) : id(n) { ++made; } P(const P &) = delete; ~P() { ++gone; } };
template<int I> P plain = P(I);
template<int I> inline P inl = P(I);
template<int I> thread_local P tls = P(I);
template<int I> [[gnu::used]] int kept = I;
struct M { template<int I> static inline P in = P(I); };
// `<1>` is only named here and used by the includer, `<2>` the reverse,
// `<3>` is only named here, `<4>` only in the includer.
inline unsigned long names() { return sizeof(plain<1>) + sizeof(inl<1>) + sizeof(tls<1>) + sizeof(kept<1>) + sizeof(M::in<1>); }
inline int uses() { return plain<2>.id + inl<2>.id + tls<2>.id + kept<2> + M::in<2>.id; }
inline unsigned long only() { return sizeof(plain<3>) + sizeof(inl<3>) + sizeof(tls<3>) + sizeof(kept<3>) + sizeof(M::in<3>); }
