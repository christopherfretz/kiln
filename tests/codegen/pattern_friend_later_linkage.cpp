// [temp.friend]/1, [namespace.memdef]/3, [basic.link]/3, [dcl.link]/5
// (spec/ast.md §4.4, WP-5134): a friend of a class template that is the
// first declaration of a function only keys the entity; the declaration
// after it keeps its own storage class and language linkage. A `static`
// definition is internal (`_ZL5freshi`, `_ZN1nL6nfreshEi`), an unused one
// emits nothing, and an `extern "C"` definition, alone or in a block
// followed by another `extern "C"` declaration the call names, is `@cfresh`
// / `@bfresh`.
template <class T> struct C {
  friend void fresh(int);
  friend void unused_fresh(int);
  friend void cfresh(int);
  friend void bfresh(int);
};
namespace n { template <class T> struct D { friend void nfresh(int); }; }
static void fresh(int) {}
static void unused_fresh(int) {}
namespace n { static void nfresh(int) {} }
extern "C" void cfresh(int) {}
extern "C" { void bfresh(int) {} }
extern "C" void bfresh(int);
void g() { fresh(1); n::nfresh(2); cfresh(3); bfresh(4); }
