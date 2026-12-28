// Instantiated at the end of the unit, with everything the initializers reach defined before the first use: no mark.
constexpr int f(int x) { return x + 5; }
struct Base { int b = 1; };
template <class T> struct Box : Base { T t; constexpr Box(T x) : t(x) {} constexpr T get() const { return t; } };
template <class T> int plain = f(sizeof(T));
template <class T> int through_class = Box<int>(3).get();
template <class T> int chained = sizeof(plain<T>) + f(1);
template <class T> struct X { static int member; static int by_member; int use() { return by_member; } };
template <class T> int X<T>::member = f(2);
template <class T> int X<T>::by_member = f(3);
template <class T> int by_function = f(4);
template <class T> int function() { static int local = f(6); return by_function<T> + local; }
template <class T> int by_deduced = f(5);
template <class T> auto deduced() { return by_deduced<T>; }
template <class T> struct V { virtual int g() { return by_vtable; } static int by_vtable; };
template <class T> int V<T>::by_vtable = f(7);
V<int> object;
int size = sizeof(deduced<int>());
int main() {
  return plain<int> + through_class<int> + chained<char> + X<int>::member + X<int>().use() + function<int>() + deduced<int>() +
         object.g();
}
