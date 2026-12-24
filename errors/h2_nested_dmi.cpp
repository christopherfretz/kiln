int g();
struct O { struct Z { int i = g();
};
template <class T> static constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
};
int main() { return O::v<int>;
}
