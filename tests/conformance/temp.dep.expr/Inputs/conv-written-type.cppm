// Module interface for conversion-id-void-t-module-image-run.cpp (WP-4704):
// exercises `COLD_CONV_WRITTEN` carrying `ColdExprData::conv_written_type`
// across BMI declaration images (`-fkiln-bmi-image`).
export module conv_written_mod;

export template<class...> using void_t = void;

export struct Fixed {
  operator void*() const { return nullptr; }
};

export template<class T, class = void> struct HasMem {
  static constexpr int v = 2;
};
template<class T>
struct HasMem<T, void_t<decltype((*(Fixed*)0).operator void_t<typename T::conv>*())>> {
  static constexpr int v = 1;
};

export template<class T>
auto call_probe(Fixed f, int) -> decltype((void)f.operator void_t<typename T::conv>*(), 1) {
  return 1;
}
export template<class T>
int call_probe(Fixed, ...) {
  return 2;
}
