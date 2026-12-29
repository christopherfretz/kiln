namespace draw { template<class T> void show(const T&) {} }
namespace draw { struct Pt { int x; }; }
namespace geo { void show(draw::Pt) {} }
namespace ui { template<class T> void render(T v) { show(v); } }
void use(draw::Pt p) { ui::render(p); }
