template <class U> struct Y { Y &operator=(const Y &) noexcept(U::nope);
};
struct Z { Y<int> y;
};
template <class T> void f(Z &a) { a = a;
} int main() {}
