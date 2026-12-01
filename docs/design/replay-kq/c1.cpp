namespace legacy { struct T { static constexpr int v = 1; }; }
namespace legacy { struct U { struct acme { struct T { static constexpr int v = 9; }; };
  static constexpr int g() { return T::v; } }; }
static_assert(legacy::U::g() == 1);
