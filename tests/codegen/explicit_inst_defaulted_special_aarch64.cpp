// WP-3972: explicit instantiation of in-class and out-of-line `= default`
// special members (all 6) and defaulted `operator==` on aarch64-unknown-linux-gnu:
// out-of-line `= default` members emit `weak_odr` even when unused, while
// in-class `= default` members (not user-provided) emit `linkonce_odr` only
// when used, matching clang 19 and clang 22.
//@ args: --target=aarch64-unknown-linux-gnu -std=c++20
struct M {
  M();
  M(const M &);
  M(M &&);
  M &operator=(const M &);
  M &operator=(M &&);
  ~M();
  bool operator==(const M &) const;
};

template <class T>
struct InClass {
  M m;
  InClass() = default;
  InClass(const InClass &) = default;
  InClass(InClass &&) = default;
  InClass &operator=(const InClass &) = default;
  InClass &operator=(InClass &&) = default;
  ~InClass() = default;
  bool operator==(const InClass &) const = default;
};
template InClass<int>::InClass();
template InClass<int>::InClass(const InClass<int> &);
template InClass<int>::InClass(InClass<int> &&);
template InClass<int> &InClass<int>::operator=(const InClass<int> &);
template InClass<int> &InClass<int>::operator=(InClass<int> &&);
template InClass<int>::~InClass();
template bool InClass<int>::operator==(const InClass<int> &) const;

// Unused in-class `= default` specialization emits no definitions.
template InClass<long>::InClass();
template InClass<long>::~InClass();

template <class T>
struct OutOfLine {
  M m;
  OutOfLine();
  OutOfLine(const OutOfLine &);
  OutOfLine(OutOfLine &&);
  OutOfLine &operator=(const OutOfLine &);
  OutOfLine &operator=(OutOfLine &&);
  ~OutOfLine();
  bool operator==(const OutOfLine &) const;
};
template <class T> OutOfLine<T>::OutOfLine() = default;
template <class T> OutOfLine<T>::OutOfLine(const OutOfLine &) = default;
template <class T> OutOfLine<T>::OutOfLine(OutOfLine &&) = default;
template <class T> OutOfLine<T> &OutOfLine<T>::operator=(const OutOfLine &) = default;
template <class T> OutOfLine<T> &OutOfLine<T>::operator=(OutOfLine &&) = default;
template <class T> OutOfLine<T>::~OutOfLine() = default;
template <class T> bool OutOfLine<T>::operator==(const OutOfLine &) const = default;

template OutOfLine<int>::OutOfLine();
template OutOfLine<int>::OutOfLine(const OutOfLine<int> &);
template OutOfLine<int>::OutOfLine(OutOfLine<int> &&);
template OutOfLine<int> &OutOfLine<int>::operator=(const OutOfLine<int> &);
template OutOfLine<int> &OutOfLine<int>::operator=(OutOfLine<int> &&);
template OutOfLine<int>::~OutOfLine();
template bool OutOfLine<int>::operator==(const OutOfLine<int> &) const;

template <class T>
struct Outer {
  struct Inner {
    M m;
    Inner();
    ~Inner();
  };
  template <class U>
  struct InnerT {
    M m;
    InnerT();
    ~InnerT();
  };
};
template <class T> Outer<T>::Inner::Inner() = default;
template <class T> Outer<T>::Inner::~Inner() = default;
template <class T> template <class U> Outer<T>::InnerT<U>::InnerT() = default;
template <class T> template <class U> Outer<T>::InnerT<U>::~InnerT() = default;

template Outer<int>::Inner::Inner();
template Outer<int>::Inner::~Inner();
template Outer<int>::InnerT<long>::InnerT();
template Outer<int>::InnerT<long>::~InnerT();

bool use_inclass(InClass<int> &a, InClass<int> &b) {
  InClass<int> c;
  InClass<int> d(a);
  InClass<int> e(static_cast<InClass<int> &&>(b));
  c = d;
  d = static_cast<InClass<int> &&>(e);
  return a == b;
}
