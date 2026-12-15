export namespace ExportSource {
template<class T> constexpr int export_pick(T*) { return 1; }
}
export namespace ExportNarrow { using ExportSource::export_pick; }
export namespace ExportSource {
constexpr int export_pick(long) { return 2; }
}
export namespace ExportWide { using ExportSource::export_pick; }
namespace esite {
export using ExportNarrow::export_pick;
export using ExportWide::export_pick;
export template<class T> constexpr int call(T t) { return export_pick(t); }
}
export inline int instantiate_export() { return esite::call((int*)nullptr); }
