int g() noexcept;
struct Z { template <class T> int f() { return __is_nothrow_constructible(Z) ? 1 : 2;
} int i = g();
};
int main() { return Z().f<int>();
}
