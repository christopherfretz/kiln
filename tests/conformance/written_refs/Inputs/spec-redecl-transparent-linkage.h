struct Arg { using Type = int; int value = 7; };
namespace n {
  template<class T> constexpr auto linked(T const& first) -> decltype(first.value);
  template<class T> constexpr auto ordinary(T const& first) -> decltype(first.value);
  template<class T> extern typename T::Type variable;
}
namespace n {
  extern "C++" {
    template<class T> constexpr auto linked(T const& second) -> decltype(second.value);
  }
  template<class T> constexpr auto ordinary(T const& second) -> decltype(second.value);
  template<class T> typename T::Type variable = 11;
}
namespace n {
  template<class T> constexpr auto linked(T const& third) -> decltype(third.value) { return third.value; }
  template<class T> constexpr auto ordinary(T const& third) -> decltype(third.value) { return third.value; }
}
