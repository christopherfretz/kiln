template<class> struct A { using type = int; };
template<class> struct B { using type = int; };

template<class T> typename A<T>::type pick() { return 0; }

int main() { return pick<char>(); }
