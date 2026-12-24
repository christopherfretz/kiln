export module m;
export { template <class T> constexpr int bv = T::none; constexpr int first = sizeof(bv<short *>); }
