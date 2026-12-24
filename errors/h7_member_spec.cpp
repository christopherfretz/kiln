int g() noexcept;
struct Z { template <class T> void f() noexcept(__is_nothrow_constructible(Z));
int i = g();
};
int main() { return noexcept(Z().f<int>()) ? 1 : 2;
}
