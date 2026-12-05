// [temp.param]/12: the class template qualifier may consume more than one head.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:36 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 15:85 warning "for friend class declaration is not supported; turning off access control for 'Inner'"
//@ diag: 18:18 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 18:42 error "cannot add a default template argument to the definition of a member of a class template"
//@ diag: 18:91 warning "for friend class declaration is not supported; turning off access control for 'Both'"
//@ diag: 21:81 warning "for friend template declaration is not supported; ignoring this friend declaration"
template<class T> struct Host {
  template<class U> struct Mid { template<class V> struct In; };
};

struct Inner {
  template<class T> template<class U = int> friend struct Host<T>::template Mid<U>::In;
};
struct Both {
  template<class T = int> template<class U = int> friend struct Host<T>::template Mid<U>::In;
};
struct Leftover {
  template<class T> template<class U> friend struct Host<T>::template Mid<int>::In;
};
