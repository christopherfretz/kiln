template <class U> struct Y { Y(const Y &) noexcept(__is_nothrow_constructible(Y, const Y &));
};
template <class T> constexpr int v = __is_nothrow_constructible(Y<int>, const Y<int> &) ? 1 : 2;
int main() { return v<int>;
}
