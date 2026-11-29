// Token-less selections for implicit conversions (spec/ast.md §18.15, WP-3706):
// converting constructor, reference-binding converting constructor, conversion
// function (contextual bool & copy-init), built-in standard conversion,
// dependent template per-specialization rows, and non-dependent inside template.
//@ std: c++20
//@ written-refs: token-less-conversions.refs
namespace n {
struct S {
  S(int);
  operator bool() const;
  operator int() const;
};
} // namespace n

void take_s(n::S);
void take_ref(const n::S &);

void non_dep(int i) {
  n::S s = 1;
  take_s(2);
  take_ref(3);
  if (s) {}
  int k = s;
  double d = i;
  if (i) {}
  (void)k; (void)d;
}

template <class To, class From> To dep_conv(From x) {
  n::S fixed = 1;
  (void)fixed;
  To r = x;
  return r;
}

template <class T> bool dep_cond(T x) {
  if (x) return true;
  return false;
}

void use_dep(n::S s, int i) {
  dep_conv<n::S>(i);
  dep_conv<int>(s);
  dep_conv<double>(i);
  dep_cond(s);
  dep_cond(i);
}
