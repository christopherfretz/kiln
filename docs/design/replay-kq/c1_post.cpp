namespace acme { struct T { static constexpr int v = 1; }; }
namespace legacy { struct U { struct acme { struct T { static constexpr int v = 9; }; };
  static constexpr int g() { return T::v; } }; }
