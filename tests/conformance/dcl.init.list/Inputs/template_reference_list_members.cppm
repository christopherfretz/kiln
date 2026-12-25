// The templates of template-reference-list-members-module-run.cpp (WP-6583).
export module template_reference_list_members;
export struct Similar { const int *const &r; };
export struct Same { const int &r; };
export struct Inner { Similar s; int n; };
export template <class> int variable() { int *q = nullptr, v; const int *const &r = {{q}}; q = &v; return r == nullptr; }
export template <class> int similar() { int *q = nullptr, v; Similar a{{{q}}}; q = &v; return a.r == nullptr; }
export template <class> int same() { int q = 1; Same a{{{q}}}; q = 2; return a.r == 1; }
export template <class> int nested() { int *q = nullptr, v; Inner a{{{{q}}}, 1}; q = &v; return a.s.r == nullptr; }
export template <class> int one_level() { int *q = nullptr, v; Similar a{{q}}; q = &v; return a.r == &v; }
