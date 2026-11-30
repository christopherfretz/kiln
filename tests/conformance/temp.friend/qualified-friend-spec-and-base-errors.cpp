// [temp.friend]/1, [dcl.meaning.general]/2: a qualified friend function
// template specialization does not look through using-directives,
// using-declarations, or base classes; a qualified friend class template or
// function with a class qualifier does not search base classes (and does not
// grant private access); and an unnamed namespace member is not found by a
// qualified friend in the enclosing namespace (WP-3806).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:20 error "no function template matches function template specialization 'tf'"
//@ diag: 30:20 error "no function template matches function template specialization 'tf'"
//@ diag: 37:21 error "no function template matches function template specialization 'tf'"
//@ diag: 46:40 error "friend declaration of 'Nested' does not match any declaration in 'Der'"
//@ diag: 51:19 error "friend declaration of 'f' does not match any declaration in 'Der'"
//@ diag: 57:37 error "friend declaration of 'peek' does not match any declaration in namespace 'N'"
//@ diag: 62:59 error "'secret' is a private member of 'S3'"
//@ diag: 48:24 note "declared private here"

namespace M1 { template<class T> int tf(T); }
namespace B1 {
  using namespace M1;
  class S {
    friend int B1::tf<int>(int);
  };
}

namespace M2 { template<class T> int tf(T); }
namespace B2 {
  using M2::tf;
  class S {
    friend int B2::tf<int>(int);
  };
}

struct BaseFn { template<class T> static int tf(T); };
struct DerFn : BaseFn {};
struct S2 {
  friend int DerFn::tf<int>(int);
};

struct Base {
  template<class> struct Nested { static int get(); };
  static int f(int);
};
struct Der : Base {};
struct S3 {
  template<class T> friend struct Der::Nested;
private:
  static constexpr int secret = 7;
};
struct S4 {
  friend int Der::f(int);
};

namespace N {
  namespace { template<class T> int peek(const T&); }
  struct S {
    template<class T> friend int N::peek(const T&);
  };
}

// Friendship was not granted through the base-class qualified friend.
template<class T> int Base::Nested<T>::get() { return S3::secret; }
int use_denied = Base::Nested<int>::get();
