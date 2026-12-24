// Nothing the unit declares uses these variables before `early` is defined: an explicit instantiation written
// before its definition, and a function defined for its return type alone, are instantiated at the end. No mark.
constexpr int early() { return 5; }
template <class T> int by_function = early();
template <class T> int function();
template int function<int>();
template <class T> int function() { return by_function<T>; }

template <class T> struct X { static int member; };
template int X<int>::member;
template <class T> int X<T>::member = early();

template <class T> int by_deduced = early();
template <class T> auto deduced() { return by_deduced<T>; }
template <class T> int asks() { return sizeof(deduced<T>()); }
int main() { return function<int>() + X<int>::member + asks<int>(); }
