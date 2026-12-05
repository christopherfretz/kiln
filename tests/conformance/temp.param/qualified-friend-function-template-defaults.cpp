// WP-4601: defaults on qualified friend function template declarations.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ args: -Wno-unsupported-friend
//@ diag: 23:18 error "default template argument not permitted on a friend template"
//@ diag: 24:18 error "default template argument not permitted on a friend template"
//@ diag: 36:18 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 36:42 error "default template argument not permitted on a friend template"
//@ diag: 37:34 error "default template argument not permitted on a friend template"
//@ diag: 38:36 error "default template argument not permitted on a friend template"
//@ diag: 39:18 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 42:36 error "default template argument not permitted on a friend template"
//@ diag: 43:36 error "default template argument not permitted on a friend template"
//@ diag: 46:18 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 47:18 error "cannot add a default template argument to the definition of a member of a class template"

struct Direct {
  template<class U> Direct(U);
  template<class U> operator U();
};
struct DirectOwner {
  template<class U = int> friend Direct::Direct(U);
  template<class U = int> friend Direct::operator U();
};

template<class T> struct Host {
  template<class U> void f(U);
  template<int> void g();
  template<class U> void operator+=(U);
  template<class U> Host(U);
  template<class U> operator U();
  void plain();
};
struct DependentOwner {
  template<class T = int> template<class U = int> friend void Host<T>::f(U);
  template<class T> template<int = 0> friend void Host<T>::g();
  template<class T> template<class U = int> friend void Host<T>::operator+=(U);
  template<class T = int> friend void Host<T>::plain();
};
struct DependentSpecialOwner {
  template<class T> template<class U = int> friend Host<T>::Host(U);
  template<class T> template<class U = int> friend Host<T>::operator U();
};
template<class T> struct Enclosing {
  template<class U = int> friend void Host<T>::f(U);
  template<class U = int> friend Host<T>::operator U();
};
template struct Enclosing<int>;
