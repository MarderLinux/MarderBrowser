$ErrorActionPreference = 'Stop'
$parameters = [System.Security.Cryptography.CngKeyCreationParameters]::new()
$parameters.ExportPolicy = [System.Security.Cryptography.CngExportPolicies]::AllowPlaintextExport
$parameters.Parameters.Add([System.Security.Cryptography.CngProperty]::new(
    'Length', [BitConverter]::GetBytes(2048), [System.Security.Cryptography.CngPropertyOptions]::None))
$key = [System.Security.Cryptography.CngKey]::Create([System.Security.Cryptography.CngAlgorithm]::Rsa,
    [System.Management.Automation.Language.NullString]::Value, $parameters)
$rsa = [System.Security.Cryptography.RSACng]::new($key)
try {
    $request = [System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
        'CN=localhost', $rsa, [System.Security.Cryptography.HashAlgorithmName]::SHA256,
        [System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $names = [System.Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
    $names.AddDnsName('localhost')
    $request.CertificateExtensions.Add($names.Build())
    $cert = $request.CreateSelfSigned([DateTimeOffset]::UtcNow.AddMinutes(-5), [DateTimeOffset]::UtcNow.AddHours(1))
    try {
        $private = $key.Export([System.Security.Cryptography.CngKeyBlobFormat]::Pkcs8PrivateBlob)
        [Console]::WriteLine(('{0}:{1}' -f [BitConverter]::ToString($cert.RawData).Replace('-', ''),
            [BitConverter]::ToString($private).Replace('-', '')))
    } finally { $cert.Dispose() }
} finally {
    $rsa.Dispose()
    $key.Dispose()
}
