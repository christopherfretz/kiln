export module m;
export { template <class T> constexpr int bv = T::none; inline int fn() { return sizeof(bv<short *>); } }
