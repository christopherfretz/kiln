// The first need is an explicit instantiation or a vtable, before `late` is defined; every use written in the source
// comes after it.
constexpr int late();
template <class T> int by_function = late();
template <class T> int by_member = late();
template <class T> int by_static = late();
template <class T> int by_virtual = late();
template <class T> int function() { return by_function<T>; }
template int function<int>();
template <class T> struct X {
  int member() { return by_member<T>; }
};
template struct X<int>;
template <class T> struct Z {
  static int data;
};
template <class T> int Z<T>::data = by_static<T>;
template int Z<int>::data;
template <class T> struct Y {
  virtual int f() { return by_virtual<T>; }
};
Y<int> object;
constexpr int late() { return 5; }
int main() { return function<int>() + X<int>().member() + Z<int>::data + object.f(); }
