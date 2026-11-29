// Token-less selections for new/delete (spec/ast.md §18.15, WP-3706):
// class-scope operator new/delete vs global ::operator new/delete,
// delete destructor vs non-class built-in destructor, placement new +
// placement delete, and dependent template per-specialization rows.
//@ std: c++20
//@ written-refs: token-less-new-delete.refs
using size_t = decltype(sizeof 0);
struct Tag {};
void *operator new(size_t, Tag);
void operator delete(void *, Tag) noexcept;

namespace n {
struct T {
  static void *operator new(size_t);
  static void operator delete(void *);
  ~T();
};
struct Plain {
  ~Plain();
};
} // namespace n

void non_dep() {
  n::T *tp = new n::T;
  delete tp;
  n::T *gp = ::new n::T;
  ::delete gp;
  n::Plain *pp = new (Tag{}) n::Plain;
  delete pp;
  int *ip = new int;
  delete ip;
}

template <class X> void dep_new_del() {
  X *p = new X;
  delete p;
}

void use_dep() {
  dep_new_del<n::T>();
  dep_new_del<int>();
}
