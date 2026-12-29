namespace draw { template<class T> void show(const T&) {} }
namespace geo { struct Pt { int x; }; void show(Pt) {} }
namespace ui { template<class T> void render(T v) { show(v); } }
void use(geo::Pt p) { ui::render(p); }
