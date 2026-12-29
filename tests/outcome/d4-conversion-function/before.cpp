using Scalar = int;
namespace calc { using Scalar = double; }
struct Reading { operator int() const; operator double() const; };
namespace units {
template<class T> auto read(const T& r) { Scalar s = r; return s; }
}
auto use(const Reading& r) { return units::read(r); }
