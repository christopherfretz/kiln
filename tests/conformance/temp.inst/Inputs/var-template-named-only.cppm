module;
extern "C" [[noreturn]] void _Exit(int);
export module named_only;
export using ::_Exit;
export {
inline int made, gone;
struct P { int id; P(int n) : id(n) { ++made; } P(const P &) = delete; ~P() { ++gone; } };
template<int I> P plain = P(I);
template<int I> inline P inl = P(I);
template<int I> [[gnu::used]] int kept = I;
struct M { template<int I> static inline P in = P(I); };
// As in var-template-named-only-pch.h.
inline unsigned long names() { return sizeof(plain<1>) + sizeof(inl<1>) + sizeof(kept<1>) + sizeof(M::in<1>); }
inline int uses() { return plain<2>.id + inl<2>.id + kept<2> + M::in<2>.id; }
inline unsigned long only() { return sizeof(plain<3>) + sizeof(inl<3>) + sizeof(kept<3>) + sizeof(M::in<3>); }
}
