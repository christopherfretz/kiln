// `annotate` in the class and on the definition of a class template's member
// function: one that has the same string is there once, with the definition's
// arguments, others are all taken (clang `DeclHasAttr`; WP-4505).
//@ expect: ir
//@ args: --target=x86_64-unknown-linux-gnu
template <class T> struct K {
  __attribute__((annotate("same"))) static int same();
  __attribute__((annotate("args", 1))) static int args();
  __attribute__((annotate("class"))) static int other();
  __attribute__((annotate("pair"), annotate("pair"))) static int pair();
  static int defined();
};
template <class T> __attribute__((annotate("same"))) int K<T>::same() { return 1; }
template <class T> __attribute__((annotate("args", 2))) int K<T>::args() { return 2; }
template <class T> __attribute__((annotate("def"))) int K<T>::other() { return 3; }
template <class T> __attribute__((annotate("size", sizeof(T)))) int K<T>::defined() { return 4; }
template <class T> int K<T>::pair() { return 5; }
template struct K<int>;
template <class T> struct L { __attribute__((annotate("in class"), annotate("in class"))) static int two() { return 6; } };
template struct L<int>;
