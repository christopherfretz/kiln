struct X { X() noexcept;
};
struct O { struct Z { X x;
Z() = default;
};
template <class T> static constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
};
int main() { return O::v<int>;
}
