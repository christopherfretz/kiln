// The templates of template-reference-list-members-pch-run.cpp (WP-6583); the module
// template_reference_list_members has the same.
struct Similar { const int *const &r; };
struct Same { const int &r; };
struct Inner { Similar s; int n; };
template <class> int variable() { int *q = nullptr, v; const int *const &r = {{q}}; q = &v; return r == nullptr; }
template <class> int similar() { int *q = nullptr, v; Similar a{{{q}}}; q = &v; return a.r == nullptr; }
template <class> int same() { int q = 1; Same a{{{q}}}; q = 2; return a.r == 1; }
template <class> int nested() { int *q = nullptr, v; Inner a{{{{q}}}, 1}; q = &v; return a.s.r == nullptr; }
template <class> int one_level() { int *q = nullptr, v; Similar a{{q}}; q = &v; return a.r == &v; }
