// [temp.inst]/12: a use that depends on a template parameter waits for the
// instantiation, in the places of `template-head-use-errors.cpp`.
//@ std: c++20
//@ expect: compile-ok
template<class T, int N> constexpr int bad() {
    static_assert(sizeof(T) == 100);
    return 0;
}

template<class T> int variable = bad<T, 0>();
template<class T> int partial = 1;
template<class T> int partial<T*> = bad<T, 1>();
struct Members {
    template<class T> static int member;
    template<class T> void function(T, int m = bad<T, 2>()) {}
};
template<class T> int Members::member = bad<T, 3>();
template<class T> void function(T, int m = bad<T, 4>()) {}
auto lambda = [](auto p, int m = bad<decltype(p), 5>()) {};
template<class T, int N = bad<T, 6>()> void head(T) {}
template<class T, int N = bad<T, 7>()> struct Class {};

// Neither does a use of the template that needs none of them.
void use() {
    function(1, 2);
    Members().function(1, 2);
    lambda(1, 2);
    head<int, 2>(1);
}
Class<int, 2> object;
int other = partial<int>;
