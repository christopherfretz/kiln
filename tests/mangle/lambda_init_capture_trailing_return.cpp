// Mangling differential: a generic lambda whose trailing return type names
// its own init-capture uses the local-entity form (`L_ZZZ...E1xE`), NOT
// `dtdefpT <name>` (which is only used inside requires-clauses; WP-3926).
// Covers plain inline functions, function templates, and class-template
// member functions.

inline auto f_inline() {
  auto l = [x = 1](auto t) -> decltype(x + t) { return x + t; };
  return l(2);
}

inline auto f_inline_two() {
  auto l = [x = 1, y = 2L](auto t) -> decltype(x + y + t) { return x + y + t; };
  return l(3);
}

template <class U>
inline auto f_tmpl(U u) {
  auto l = [x = u](auto t) -> decltype(x + t) { return x + t; };
  return l(2);
}

template <class U>
struct S {
  auto m(U u) {
    auto l = [x = u](auto t) -> decltype(x + t) { return x + t; };
    return l(2);
  }
};

int use_all() {
  S<int> si;
  S<double> sd;
  return f_inline() + static_cast<int>(f_inline_two()) + f_tmpl(1) +
         static_cast<int>(f_tmpl(1.5)) + si.m(1) + static_cast<int>(sd.m(2.5));
}
