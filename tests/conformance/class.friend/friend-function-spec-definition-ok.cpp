// [class.friend]/6: positive controls that must remain accepted —
// non-defining friend function template specializations, in-class definitions
// of non-template friend functions, and in-class definitions of unqualified
// friend function templates.
//@ strict-diags
using size_t = decltype(sizeof(0));
struct Tag {};
namespace N {
template <class T> void g(T *);
}
template <class T> void g(T *);
template <class T> bool operator==(T, T);
template <class T> void operator delete(void *, T *) noexcept;
template <class T> void *operator new(size_t, T *) noexcept;
template <class T> void operator delete[](void *, T *) noexcept;
template <class T> void *operator new[](size_t, T *) noexcept;
template <char... Cs> int operator""_x();

struct B {
  friend void g<>(B *);
  friend void g<B>(B *);
  friend void N::g<>(B *);
  friend void ::g<>(B *);
  friend bool operator==<>(B, B);
  friend void operator delete<>(void *, Tag *) noexcept;
  friend void *operator new<>(size_t, Tag *) noexcept;
  friend void operator delete[]<>(void *, Tag *) noexcept;
  friend void *operator new[]<>(size_t, Tag *) noexcept;
  friend int operator""_x<'1'>();
  friend void f(B *) {}
  template <class T> friend void tf(T *) {}
};

template <class U> struct TB {
  friend void g<>(TB *);
  friend void N::g<>(TB *);
  friend void f_t(TB *) {}
  template <class T> friend void tf_t(T *) {}
};

TB<int> tb;
