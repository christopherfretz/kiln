// WP-4577: every template head participates in the qualified declaration.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:36 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 16:18 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 20:18 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 20:42 error "cannot add a default template argument to the definition of a member of a class template"

template<class T> struct Host { template<class U> struct Member; };
struct Owner {
  template<class T> template<class U = int> friend struct Host<T>::Member;
};

struct Outer {
  template<class T = int> template<class U> friend struct Host<T>::Member;
};

struct Both {
  template<class T = int> template<class U = int> friend struct Host<T>::Member;
};
