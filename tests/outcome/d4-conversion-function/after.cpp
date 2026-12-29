using Scalar = int;
namespace calc { using Scalar = double; }
struct Reading { operator int() const; operator double() const; };
namespace calc {
template<class T> auto read(const T& r) { Scalar s = r; return s; }
}
auto use(const Reading& r) { return calc::read(r); }
