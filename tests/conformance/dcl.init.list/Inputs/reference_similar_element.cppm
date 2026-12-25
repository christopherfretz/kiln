// reference-similar-element.h as a module (WP-6525).
export module reference_similar_element;
export {
struct Init { const int *const &r; Init(int *&q) : r{q} {} };
struct Agg { const int *const &r; };
inline const int *const &back(int *&q) { return {q}; }
template <class T> const T *const &template_back(T *&q) { return {q}; }
template <class T> int local() { T v = 0, *q = nullptr; const T *const &r = {q}; q = &v; return r == &v; }
template <class T> int non_dependent() { static int v; int *q = nullptr; const int *const &r = {q}; q = &v; return r == &v; }
template <class T> int nested() { T v = 0, *q = nullptr; const T *const &r = {{q}}; q = &v; return r == nullptr; }
inline int same(const int *const &r, int **a) { return &r == a; }
template <class T> int argument() { T *q = nullptr; return same({q}, &q); }
template <class T> int member() { int *q = nullptr; Init i(q); Agg a{{q}}; return &i.r == &q && &a.r == &q; }
}
