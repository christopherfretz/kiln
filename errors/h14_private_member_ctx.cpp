class Z { struct X { X() noexcept;
} x;
Z() = default;
template <class T> static constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
friend int main();
};
int main() { return Z::v<int>;
}
