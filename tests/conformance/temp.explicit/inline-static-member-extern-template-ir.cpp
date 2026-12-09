// [temp.explicit]/8,12,14, [class.static.data]/3,4 (WP-4896): `extern template`
// declarations suppress emission of `static inline` and `static constexpr`
// static data member definitions (emitting `external global` for non-const
// members and `available_externally constant` for odr-used `constexpr` members
// while still constant-folding rvalue reads), and an explicit instantiation
// following an explicit specialization declaration emits no definition.
//@ expect: ir
//@ std: c++20

int compute();

template <class T> struct C {
  static inline int i = 4;
  static inline int d = compute();
  static constexpr int k = 7;
};

extern template int C<long>::i;
extern template int C<long>::d;
extern template const int C<long>::k;

int get_i() { return C<long>::i; }
int get_d() { return C<long>::d; }
int get_k_val() { return C<long>::k; }
const int *get_k_addr() { return &C<long>::k; }

template <class T> struct Whole {
  static inline int i = 4;
  static constexpr int k = 7;
};

extern template struct Whole<long>;

int get_whole_i() { return Whole<long>::i; }
const int *get_whole_k() { return &Whole<long>::k; }

template <class T> T v_spec = T(3);
template <> extern int v_spec<int>;
template int v_spec<int>;
