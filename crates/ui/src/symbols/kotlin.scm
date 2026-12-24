; After tree-sitter-kotlin-sg's tags.scm (MIT).
(class_declaration "interface" (type_identifier) @name) @definition.interface
(class_declaration "enum" (type_identifier) @name) @definition.enum
(class_declaration (type_identifier) @name) @definition.class
(object_declaration (type_identifier) @name) @definition.class
(companion_object (type_identifier) @name) @definition.class
(type_alias (type_identifier) @name) @definition.type
(class_body
  (function_declaration (simple_identifier) @name) @definition.method)
(function_declaration (simple_identifier) @name) @definition.function
(source_file
  (property_declaration
    (variable_declaration (simple_identifier) @name)) @definition.constant)
(class_body
  (property_declaration
    (variable_declaration (simple_identifier) @name)) @definition.constant)
