// [temp.explicit]/3: an explicit instantiation of a class names a
// specialization by a simple-template-id; `[extern] template class x {};`
// with a plain name defines no specialization. clang: "class cannot be
// defined in an explicit instantiation" at the `{` (or the `:` of a
// base-clause), recovering as the class definition without the `template`
// (the `static_assert` sees it). Reduced from GCC
// g++.old-deja/g++.pt/explicit69.C. WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:18 error "class cannot be defined in an explicit instantiation; if this declaration is meant to be a class definition, remove the 'template' keyword"
//@ diag: 17:26 error "class cannot be defined in an explicit instantiation"
//@ diag: 18:19 error "class cannot be defined in an explicit instantiation"
//@ diag: 19:18 error "class cannot be defined in an explicit instantiation"
struct B { static constexpr int v = 1; };

template class x {};
extern template struct y { static constexpr int v = 2; };
template struct z : B { static constexpr int w = 3; };
template union u { int i; };
static_assert(sizeof(x) == 1 && y::v == 2 && z::v + z::w == 4 && sizeof(u) == sizeof(int));
