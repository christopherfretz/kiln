// Out-of-class `inline` and `constexpr` definitions of class template static
// data members: implicit instantiations, explicit instantiations, explicit
// specializations, member classes, and `alignas` on the out-of-class
// definition match clang's linkage, comdats, and alignment.
template <class T> struct OD { static const int x; };
template <class T> inline const int OD<T>::x = 1;

template <class T> struct ODA { static const int x; };
template <class T> alignas(64) inline const int ODA<T>::x = 11;

template <class T> struct TC { static const int x; };
template <class T> constexpr int TC<T>::x = sizeof(T);

template <class T> struct TCA { static const int x; };
template <class T> alignas(64) constexpr int TCA<T>::x = 12;

template <class T> struct Outer {
  struct Inner { static const int x; static const int y; };
};
template <class T> inline const int Outer<T>::Inner::x = 3;
template <class T> constexpr int Outer<T>::Inner::y = 4;

// Explicit specializations keep their own linkage (not inherited from pattern).
template <> const int OD<char>::x = 2;
template <> constexpr int TC<char>::x = 20;

// Non-template class and explicit class template specialization with
// out-of-class `alignas` + `constexpr` preserve their alignment.
struct NCA { static const int y; };
alignas(32) constexpr int NCA::y = 5;

template <class T> struct ES { static const int x; };
template <> struct ES<long> { static const int x; };
alignas(16) constexpr int ES<long>::x = 11;

// Explicit instantiation definitions emit weak_odr with pattern attributes.
template struct OD<long>;
template struct ODA<long>;
template struct TC<long>;
template struct TCA<long>;

static_assert(TC<long>::x == sizeof(long));
static_assert(Outer<int>::Inner::y == 4);

const int *addrs() {
  static const int *table[] = {
    &OD<int>::x,
    &ODA<int>::x,
    &TC<int>::x,
    &TCA<int>::x,
    &Outer<int>::Inner::x,
    &Outer<int>::Inner::y,
    &OD<char>::x,
    &TC<char>::x,
    &NCA::y,
    &ES<long>::x,
    &OD<long>::x,
    &ODA<long>::x,
    &TC<long>::x,
    &TCA<long>::x,
  };
  return table[0];
}
