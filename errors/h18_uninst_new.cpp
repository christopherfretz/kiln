template <class U> struct Y { Y() noexcept(U::nope);
};
struct Z { Y<int> y;
};
template <class T> void f() { new Z;
} int main() {}
