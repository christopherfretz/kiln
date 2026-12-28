#pragma once
struct P { P(int); ~P(); int id; };
template<int I> P plain = P(I);
template<int I> static const P internal = P(I);
template<int I> inline P inl = P(I);
template<int I> [[gnu::used]] int kept = I;
struct M { template<int I> static inline P in = P(I); };
// `<1>` is named here, `<2>` is used here.
inline unsigned long pch_names = sizeof(plain<1>) + sizeof(internal<1>) + sizeof(inl<1>) + sizeof(kept<1>) + sizeof(M::in<1>);
inline int pch_uses() { return plain<2>.id + internal<2>.id + inl<2>.id + kept<2> + M::in<2>.id; }
