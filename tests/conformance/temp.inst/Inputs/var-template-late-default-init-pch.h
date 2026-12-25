// WP-5674: declares static data member templates and uses two of them; the
// including file has the definitions, without initializers.
inline int made, gone;
struct D {
  int id;
  D() : id(7) { ++made; }
  ~D() { ++gone; }
};
struct M {
  template <class T> static T early;
  template <class T> static T late;
  template <class T> static T bound[];
  template <class T> static T named;
};
inline int in_header() { return M::early<D>.id + M::bound<D>[2].id; }
inline unsigned long size = sizeof(M::named<D>);
