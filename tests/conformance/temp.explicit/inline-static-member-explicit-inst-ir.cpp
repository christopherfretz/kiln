// [temp.explicit]/3,8,10,12, [class.static.data]/3,4 (WP-4896): explicit
// instantiation definitions of `static inline` and `static constexpr` static
// data members (constant init, dynamic init, zero init, `alignas`, aggregate,
// `constinit`, `thread_local`, nested class, whole-class, non-inline static,
// same-TU implicit use before/after, `extern template` followed by `template`,
// explicit specialization followed by explicit instantiation, and anonymous
// namespace internal linkage) match clang's linkage, comdat, `constant`,
// alignment, and initializers.
//@ expect: ir
//@ std: c++20

int compute();

struct Agg {
  int a;
  double b;
};

template <class T> struct C {
  static inline int i = 4;
  static inline int d = compute();
  static constexpr int k = 7;
  static constexpr int k2 = 8;
  static inline const int ic = 11;
  static inline int z;
  alignas(32) static inline int aligned = 5;
  static inline Agg agg = {1, 2.5};
  static constexpr Agg cagg = {3, 4.5};
  constinit static inline int ci = 12;
  thread_local static inline int tl = 6;
  static const int c = 9;
  static int x;
};

template <class T> const int C<T>::c;
template <class T> int C<T>::x = 3;

template int C<long>::i;
template int C<long>::d;
template const int C<long>::k;
template constexpr int C<long>::k2;
template const int C<long>::ic;
template int C<long>::z;
template int C<long>::aligned;
template Agg C<long>::agg;
template const Agg C<long>::cagg;
template int C<long>::ci;
template int C<long>::tl;
template const int C<long>::c;
template int C<long>::x;

template <class T> struct Whole {
  static inline int i = 4;
  static constexpr int k = 7;
  static int x;
};
template <class T> int Whole<T>::x = 3;
template struct Whole<long>;

template <class T> struct Outer {
  struct Inner {
    static inline int i = 14;
    static constexpr int k = 17;
  };
};
template int Outer<long>::Inner::i;
template const int Outer<long>::Inner::k;

template <class T> struct UseAfter {
  static inline int i = 4;
  static constexpr int k = 7;
};
template int UseAfter<long>::i;
template const int UseAfter<long>::k;
int get_after_i() { return UseAfter<long>::i; }
const int *get_after_k() { return &UseAfter<long>::k; }

template <class T> struct UseBefore {
  static inline int i = 4;
  static constexpr int k = 7;
};
int get_before_i() { return UseBefore<long>::i; }
const int *get_before_k() { return &UseBefore<long>::k; }
template int UseBefore<long>::i;
template const int UseBefore<long>::k;

template <class T> struct ExtThenDef {
  static inline int i = 4;
  static constexpr int k = 7;
};
extern template int ExtThenDef<long>::i;
extern template const int ExtThenDef<long>::k;
template int ExtThenDef<long>::i;
template const int ExtThenDef<long>::k;

template <class T> struct SpecThenInst {
  static inline int i = 4;
};
template <> int SpecThenInst<int>::i = 99;
template int SpecThenInst<int>::i;

namespace {
template <class T> struct Anon {
  static inline int i = 4;
  static constexpr int k = 7;
};
template int Anon<long>::i;
template const int Anon<long>::k;
} // namespace
