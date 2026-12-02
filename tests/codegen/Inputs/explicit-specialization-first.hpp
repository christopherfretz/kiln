namespace legacy {
template<class T> int f(T) { return 0; }
template<class T> int forward(T) { return 0; }
template<class T> int declared(T) { return 0; }
template<class T> struct C {};
struct M { template<class T> static int member(T) { return 0; } };
}
struct Y {};
