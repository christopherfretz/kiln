// Diagnostic ids `ext_*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

ext_bad_cxx_cast_qualifiers_away_incoherent = ExtWarn [CastQualUnrelated] (3) "ISO C++ does not allow {0:const_cast|static_cast|reinterpret_cast|dynamic_cast|C-style cast|functional-style cast} from {1} to {2} because it casts away qualifiers, even though the source and destination types are unrelated";
// WP-1435: before C23, pointers to differently qualified arrays (GCC's
// -Wpedantic wording; clang is silent, spec/diag.md D17).
ext_c_array_pointer_qualifiers = Extension [C23ArrayPointerQualifiers] (0) "invalid use of pointers to arrays with different qualifiers in ISO C before C23";
ext_cxx17_attr = Extension [Cxx17AttributeExtensions] (1) "use of the '{0}' attribute is a C++17 extension";
ext_cxx20_attr = Extension [Cxx20AttributeExtensions] (1) "use of the '{0}' attribute is a C++20 extension";
ext_cxx23_attr = Extension [Cxx23AttributeExtensions] (1) "use of the '{0}' attribute is a C++23 extension";
ext_cxx_type_aware_allocators = ExtWarn [ExtCxxTypeAwareAllocators] (0) "type aware allocators are a Clang extension";
ext_kiln_define_member = Warning [KilnExtension] (0) "'__kiln_define_member' is a kiln extension; use 'std::meta::define_aggregate'";
ext_pointer_to_const_ref_member_on_rvalue = Extension [Cxx20Extensions] (0) "invoking a pointer to a 'const &' member function on an rvalue is a C++20 extension";
// WP-1466: CWG2237, a simple-template-id as a constructor or destructor
// name in C++20 (GCC's -Wtemplate-id-cdtor words; clang 19 and 22 are
// silent, spec/diag.md D18).
ext_template_id_cdtor = ExtWarn [TemplateIdCdtor] (1) "template-id not allowed for {0:constructor|destructor} in C++20";
