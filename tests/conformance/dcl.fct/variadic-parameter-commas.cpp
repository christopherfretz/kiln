// [dcl.fct]/1, WP-4541: both varargs spellings form the same parameter type.
//@ std: c++20
//@ args: -pedantic-errors
//@ expect: compile-ok

void with_comma(int, ...);
void without_comma(int...);
typedef void Function(int, ...);
typedef void Omitted(int...);
static_assert(__is_same(Function, Omitted));
static_assert(__is_same(decltype(with_comma), Function));
static_assert(__is_same(decltype(without_comma), Function));
auto lambda_with_comma = [](int, ...) {};
auto lambda_without_comma = [](int...) {};
void call() {
    lambda_with_comma(1, 2);
    lambda_without_comma(1, 2);
}
