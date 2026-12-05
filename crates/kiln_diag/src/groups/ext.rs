// Warning groups named by `ext_*` ids (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

C23ArrayPointerQualifiers = "c23-array-pointer-qualifiers" [];
CastQualUnrelated = "cast-qual-unrelated" [];
Cxx17AttributeExtensions = "c++17-attribute-extensions" [];
Cxx20AttributeExtensions = "c++20-attribute-extensions" [];
Cxx23AttributeExtensions = "c++23-attribute-extensions" [];
ExtCxxTypeAwareAllocators = "ext-cxx-type-aware-allocators" [];
KilnExtension = "kiln-extension" [];
// WP-1466: GCC's group name (clang has none).
TemplateIdCdtor = "template-id-cdtor" [];
