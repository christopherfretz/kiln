template <class U> struct Y { Y() noexcept(U::nope);
};
struct Z { Y<int> y;
};
template <class T> void f() { Z z;
} int main() {}
