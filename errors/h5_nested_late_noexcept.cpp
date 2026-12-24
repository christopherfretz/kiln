struct O { struct Z { Z() noexcept(sizeof(O) > 0);
char c;
};
template <class T> static constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
int i;
};
int main() { return O::v<int>;
}
