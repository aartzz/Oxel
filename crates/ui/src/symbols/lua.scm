; After tree-sitter-lua's tags.scm (MIT).
(function_declaration
  name: (method_index_expression method: (identifier) @name)) @definition.method
(function_declaration
  name: [
    (identifier) @name
    (dot_index_expression field: (identifier) @name)
  ]) @definition.function
(assignment_statement
  (variable_list
    .
    name: [
      (identifier) @name
      (dot_index_expression field: (identifier) @name)
    ])
  (expression_list
    .
    value: (function_definition))) @definition.function
(table_constructor
  (field
    name: (identifier) @name
    value: (function_definition)) @definition.method)
