struct Z { Z() noexcept(__is_nothrow_constructible(Z, int));
Z(int);
};
template <class T> constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
int main() { return v<int>;
}
