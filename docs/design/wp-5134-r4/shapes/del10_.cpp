struct X { int v; };
namespace n { template <class T> struct Del { friend bool operator==(const X&, const X&) = delete; T x{}; }; }
namespace n { bool operator==(const X&, const X&); }
