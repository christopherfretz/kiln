export module redecl_exports;
export struct Arg { int value = 7; };
namespace n {
  export {
    template<class T> constexpr auto block(T const& first) -> decltype(first.value);
  }
  export template<class T> constexpr auto singleton(T const& first) -> decltype(first.value);
}
namespace n {
  export {
    template<class T> constexpr auto block(T const& second) -> decltype(second.value);
  }
  export template<class T> constexpr auto singleton(T const& second) -> decltype(second.value);
}
namespace n {
  template<class T> constexpr auto block(T const& third) -> decltype(third.value) { return third.value; }
  template<class T> constexpr auto singleton(T const& third) -> decltype(third.value) { return third.value; }
}
