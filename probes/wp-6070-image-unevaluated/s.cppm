export module m;
export { template <class T> struct S { static constexpr int v = T::none; }; constexpr int first = sizeof(S<int>::v); }
