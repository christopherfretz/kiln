template<class T> constexpr bool cv = true;
decltype(static_cast<void(*)() noexcept(cv<int>)>(nullptr)) p;
static_assert(noexcept(p()));
