let
    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText("i45WSlTSUTJUitWJVkpS0skrzcmJjQUA", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [A = _t, #"B C" = _t]),
    #"Changed Type" = Table.TransformColumnTypes(Source,{{"A", type text}, {"B C", Int64.Type}})
in
    #"Changed Type"
