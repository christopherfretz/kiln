// [class.friend]/9: a friend that names a private member template's
// specialization, in a class template that B befriends (clang 19/22, GCC
// 14/16; GCC 13 rejects the two template-ids). WP-5928.
//@ args: -std=c++20
//@ strict-diags
class B {
  template <class T> friend struct A;
  template <class T> constexpr int m(T);
  template <class T> B(T);
  template <class T> operator T *();
};
template <class T> struct A {
  friend int B::m<T>(T);
  friend int B::m(T);
  friend constexpr int B::m(T *);
  friend B::B(T);
  friend B::operator T *();
  friend int B::m<int>(int);
  friend int B::m(int);
  friend B::B(int);
};
A<int> a;
A<char> b;
