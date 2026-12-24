; After tree-sitter-go's tags.scm (MIT).
(type_spec name: (type_identifier) @name type: (struct_type)) @definition.struct
(type_spec name: (type_identifier) @name type: (interface_type)) @definition.interface
(type_spec name: (type_identifier) @name) @definition.type
(method_declaration name: (field_identifier) @name) @definition.method
(function_declaration name: (identifier) @name) @definition.function
(source_file
  (const_declaration
    (const_spec name: (identifier) @name) @definition.constant))
