#define FUNCTION(n, ...) template <class T> int n(typename __VA_ARGS__<T> *) { static int calls; return ++calls; }
FUNCTION(f0, X<S<int>>::template Member)
FUNCTION(f1, X<S<char>>::template Typedef)
FUNCTION(f2, X<S<bool>>::template Size)
FUNCTION(f3, X<S<float>>::template Nested)
FUNCTION(f4, X<S<double>>::template NestedSize)
FUNCTION(f5, X<S<long>>::template Enumerator)
FUNCTION(f6, X<short>::template OwnSize)
FUNCTION(f7, X<short>::template Own)
FUNCTION(f8, X<short>::template Object)
FUNCTION(f9, X<S<unsigned>>::template TypedefSize)
FUNCTION(f10, X<Base<char16_t>>::template Align)
FUNCTION(f11, X<Base<char32_t>>::template Member)
FUNCTION(f12, W<P>::template Size)
FUNCTION(f13, W<P>::template Member)
FUNCTION(f14, X<short>::template Other)
FUNCTION(f15, X<short>::template OtherConst)
FUNCTION(f16, X<short>::template InnerSize)
FUNCTION(f17, X<short>::template Inner)
inline constexpr int forms = 18;
static int call(int k) {
  auto *p = static_cast<V<false> *>(nullptr);
  switch (k) {
    case 0: return f0<Z>(p);
    case 1: return f1<Z>(p);
    case 2: return f2<Z>(p);
    case 3: return f3<Z>(p);
    case 4: return f4<Z>(p);
    case 5: return f5<Z>(p);
    case 6: return f6<Z>(p);
    case 7: return f7<Z>(p);
    case 8: return f8<Z>(p);
    case 9: return f9<Z>(p);
    case 10: return f10<Z>(p);
    case 11: return f11<Z>(p);
    case 12: return f12<Z>(p);
    case 13: return f13<Z>(p);
    case 14: return f14<Z>(p);
    case 15: return f15<Z>(p);
    case 16: return f16<Z>(p);
    case 17: return f17<Z>(p);
  }
  return -1;
}
